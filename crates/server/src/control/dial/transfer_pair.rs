use super::{
    CallKey, CallState, Control, ControlError, DialBranches, DialForkState, DialToken, Effect,
};

use crate::control::call_pairs::ActivePair;
use rusterisk_core::{CallPairDecision, OwnedCallPair};

pub(in crate::control) struct TransferPair {
    pub parent: CallKey,
    pub peer: CallKey,
    pub bridge: u64,
    connection: Connection,
}

enum Connection {
    Dial(DialToken),
    Linked(OwnedCallPair),
}

pub(in crate::control) enum DetachedPair {
    Dial(DialBranches),
    Linked([CallKey; 2]),
}

impl DetachedPair {
    pub(in crate::control) fn parent(&self) -> &CallKey {
        match self {
            Self::Dial(dial) => &dial.parent,
            Self::Linked([parent, _]) => parent,
        }
    }
}

impl Control {
    fn linked_state(&self, members: &[CallKey; 2]) -> Result<OwnedCallPair, ControlError> {
        let call = |key: &CallKey| {
            self.channels
                .by_key(key)
                .filter(|entry| entry.dial.is_none() && self.dial_branch(key).is_none())
                .map(|entry| entry.call)
                .ok_or(ControlError::Unsupported)
        };
        OwnedCallPair::new(call(&members[0])?, call(&members[1])?)
            .map_err(|_| ControlError::Unsupported)
    }

    pub(in crate::control) fn transfer_pair(
        &self,
        source: &CallKey,
    ) -> Result<TransferPair, ControlError> {
        let entry = self
            .channels
            .by_key(source)
            .ok_or(ControlError::NotFound("Transfer source not found"))?;
        let bridge = entry.call.bridge().ok_or(ControlError::Unsupported)?;
        let (parent, peer, connection) = if let Some(pair) = self.call_pairs.get(&bridge) {
            if pair.state != self.linked_state(&pair.members)? {
                return Err(ControlError::Unsupported);
            }
            let [parent, peer] = pair.members.clone();
            (parent, peer, Connection::Linked(pair.state))
        } else {
            let parent = if entry.dial.is_some() {
                source.clone()
            } else {
                self.dial_branch(source)
                    .ok_or(ControlError::Unsupported)?
                    .parent
            };
            let dial = self
                .channels
                .by_key(&parent)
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
            if dial.bridge != Some(bridge) {
                return Err(ControlError::Unsupported);
            }
            (parent, peer, Connection::Dial(dial.token))
        };
        if source != &parent && source != &peer {
            return Err(ControlError::Unsupported);
        }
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
            connection,
        })
    }

    pub(in crate::control) fn detach_transfer_pair(
        &mut self,
        pair: &TransferPair,
    ) -> Result<DetachedPair, ControlError> {
        let token = match pair.connection {
            Connection::Linked(state) => {
                let current = self
                    .call_pairs
                    .get_mut(&pair.bridge)
                    .ok_or(ControlError::Conflict("Linked pair disappeared"))?;
                if current.state != state
                    || current.state.retire(pair.bridge)
                        != (CallPairDecision::ReleaseBridge {
                            release: pair.bridge,
                        })
                {
                    return Err(ControlError::Conflict("Linked pair changed"));
                }
                let released = self
                    .call_pairs
                    .remove(&pair.bridge)
                    .ok_or(ControlError::Conflict("Linked pair disappeared"))?;
                return Ok(DetachedPair::Linked(released.members));
            }
            Connection::Dial(token) => token,
        };
        let entry = self.channels.require_key_mut(&pair.parent)?;
        if !entry
            .dial
            .as_ref()
            .is_some_and(|dial| dial.token == token && dial.bridge == Some(pair.bridge))
        {
            return Err(ControlError::Conflict("Transfer Dial changed"));
        }
        entry
            .dial
            .take()
            .map(DetachedPair::Dial)
            .ok_or(ControlError::Conflict("Transfer dial disappeared"))
    }

    pub(in crate::control) fn restore_transfer_pair(
        &mut self,
        pair: DetachedPair,
        generation: u64,
    ) -> Result<Effect, ControlError> {
        let mut dial = match pair {
            DetachedPair::Linked(members) => {
                let state = self.linked_state(&members)?;
                if state.bridge() != generation || self.call_pairs.contains_key(&generation) {
                    return Err(ControlError::Conflict("Restored bridge changed"));
                }
                let [parent, peer] = members.clone();
                self.call_pairs
                    .insert(generation, ActivePair { state, members });
                return Ok(Effect::DialBridge {
                    parent,
                    generation,
                    peer: Some(peer),
                });
            }
            DetachedPair::Dial(dial) => dial,
        };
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
