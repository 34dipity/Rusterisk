use super::{CallKey, Control, ControlError, Effect, Outcome};
use rusterisk_api::{calls::CallSide, ChannelId};
use rusterisk_core::{CallState, DtmfDigit, DtmfTiming};

impl Control {
    pub(crate) fn participant(
        &self,
        root: &CallKey,
        side: CallSide,
    ) -> Result<CallKey, ControlError> {
        let bridge = self
            .talking_bridge(root)
            .ok_or(ControlError::Conflict("Call has no answering phone"))?;
        match side {
            CallSide::Source => Ok(root.clone()),
            CallSide::Destination => self
                .channels
                .iter()
                .find(|(id, entry)| {
                    *id != &root.id
                        && entry.call.bridge() == Some(bridge)
                        && entry.call.state() == CallState::Up
                })
                .map(|(id, entry)| CallKey {
                    id: id.clone(),
                    generation: entry.call.generation(),
                })
                .ok_or(ControlError::Conflict("Destination left the call")),
        }
    }

    pub(crate) fn send_digits(
        &mut self,
        channel: ChannelId,
        digits: &str,
        timing: DtmfTiming,
    ) -> Result<Outcome, ControlError> {
        if digits.is_empty() || digits.len() > 32 {
            return Err(ControlError::Invalid("Invalid DTMF digits"));
        }
        let mut values = [DtmfDigit::Zero; 32];
        for (index, symbol) in digits.chars().enumerate() {
            values[index] = DtmfDigit::from_symbol(symbol)
                .ok_or(ControlError::Invalid("Invalid DTMF digits"))?;
        }
        let entry = self
            .channels
            .get_mut(&channel)
            .ok_or(ControlError::NotFound("Channel not found"))?;
        if entry.call.state() != CallState::Up {
            return Err(ControlError::InvalidState("Channel in invalid state"));
        }
        let outbox = entry.dtmf.as_mut().ok_or(ControlError::Unsupported)?;
        let command = outbox.admit(&values[..digits.len()], timing)?;
        let mut outcome = Outcome::empty();
        outcome.effects.push(Effect::Dtmf {
            key: CallKey {
                id: channel,
                generation: entry.call.generation(),
            },
            command,
        });
        Ok(outcome)
    }
}
