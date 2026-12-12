use super::{
    CallKey, CallState, Control, ControlError, DialBranches, DialForkState, DialToken, Effect,
};

pub(in crate::control) struct TransferPair {
    pub parent: CallKey,
    pub peer: CallKey,
    pub bridge: u64,
    pub token: DialToken,
}

impl Control {
    pub(in crate::control) fn transfer_dial_pair(
        &self,
        source: &CallKey,
    ) -> Result<TransferPair, ControlError> {
        let entry = self
            .channels
            .by_handle(source.handle())
            .ok_or(ControlError::NotFound("Transfer source not found"))?;
        let parent = if entry.dial.as_ref().is_some() {
            source.clone()
        } else {
            self.dial_branch(source)
                .ok_or(ControlError::Unsupported)?
                .parent
        };
        let dial = self
            .channels
            .by_handle(parent.handle())
            .and_then(|entry| entry.dial.as_ref())
            .ok_or(ControlError::Unsupported)?;
        let DialForkState::Bridged { winner } = dial.fork.state() else {
            return Err(ControlError::Unsupported);
        };
        let peer = dial
            .children
            .get(usize::from(winner))
            .ok_or(ControlError::Unsupported)?
            .clone();
        if source != &parent && source != &peer {
            return Err(ControlError::Unsupported);
        }
        let bridge = dial.bridge.ok_or(ControlError::Unsupported)?;
        let mut members = 0;
        for (id, entry) in self.channels.iter() {
            if entry.call.state() != CallState::Ended && entry.call.bridge() == Some(bridge) {
                if !((id == &parent.id && entry.call.generation() == parent.generation)
                    || (id == &peer.id && entry.call.generation() == peer.generation))
                {
                    return Err(ControlError::Unsupported);
                }
                members += 1;
            }
        }
        if members != 2 {
            return Err(ControlError::Unsupported);
        }
        Ok(TransferPair {
            parent,
            peer,
            bridge,
            token: dial.token,
        })
    }

    pub(in crate::control) fn detach_transfer_dial(
        &mut self,
        pair: &TransferPair,
    ) -> Result<DialBranches, ControlError> {
        let entry = self
            .channels
            .by_handle_mut(pair.parent.handle())
            .ok_or(ControlError::Conflict("Transfer parent changed"))?;
        if !entry
            .dial
            .as_ref()
            .is_some_and(|dial| dial.token == pair.token && dial.bridge == Some(pair.bridge))
        {
            return Err(ControlError::Conflict("Transfer Dial changed"));
        }
        entry
            .dial
            .take()
            .ok_or(ControlError::Conflict("Transfer dial disappeared"))
    }

    pub(in crate::control) fn restore_dial(
        &mut self,
        mut dial: DialBranches,
        generation: u64,
    ) -> Result<Effect, ControlError> {
        let DialForkState::Bridged { winner } = dial.fork.state() else {
            return Err(ControlError::Conflict("Transfer pair changed"));
        };
        let peer = dial
            .children
            .get(usize::from(winner))
            .ok_or(ControlError::Conflict("Transfer peer disappeared"))?
            .clone();
        let parent = dial.parent.clone();
        let entry = self.channels.require_key_mut(&parent)?;
        dial.bridge = Some(generation);
        entry.dial = Some(dial);
        Ok(Effect::DialBridge {
            parent,
            generation,
            peer: Some(peer),
        })
    }
}
