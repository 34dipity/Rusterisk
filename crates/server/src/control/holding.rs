use super::{playback::PlaybackMode, CallKey, Control, ControlError, Effect, Outcome};
use crate::media::PlaybackControl;
use rusterisk_api::{calls::CallSide, SoundId};
use rusterisk_core::{Call, MediaState, MediaTaskState};

fn gate(key: &CallKey, call: Call) -> Effect {
    Effect::Gate {
        key: key.clone(),
        gate: call.audio_gate(),
        generated_audio_gate: call.generated_audio_gate(),
    }
}

impl Control {
    pub(super) fn held(&self, phone: &CallKey) -> bool {
        self.channels
            .by_key(phone)
            .is_some_and(|entry| entry.call.media() == MediaState::Held)
    }

    pub(crate) fn hold_phone(
        &mut self,
        phone: &CallKey,
        sound: Option<SoundId>,
    ) -> Result<Outcome, ControlError> {
        let mut outcome = Outcome::empty();
        if self.held(phone) {
            return Ok(outcome);
        }
        let call = self.channels.require_key_mut(phone)?.call.hold()?;
        // A hold without room for its sound leaves the call unchanged.
        if let Some(sound) = sound {
            self.queue_playback(phone, sound, PlaybackMode::WhileHeld)?;
        }
        self.channels.require_key_mut(phone)?.call = call;
        outcome.effects.push(gate(phone, call));
        self.next_playback(phone, &mut outcome)?;
        Ok(outcome)
    }

    /// Returns a held phone to the conversation and leaves every other phone unchanged.
    pub(crate) fn resume_phone(&mut self, phone: &CallKey) -> Result<Outcome, ControlError> {
        let mut outcome = Outcome::empty();
        if !self.held(phone) {
            return Ok(outcome);
        }
        let entry = self.channels.require_key_mut(phone)?;
        entry.call = entry.call.resume()?;
        outcome.effects.push(gate(phone, entry.call));
        let Some(token) = self.hold_sound(phone) else {
            return Ok(outcome);
        };
        match self.media_tasks(phone)?.state(token) {
            Some(MediaTaskState::Queued) => self.forget_playback(phone, token)?,
            Some(MediaTaskState::Active | MediaTaskState::Paused) => {
                self.play_once(token);
                outcome.effects.push(Effect::ControlPlayback {
                    token,
                    operation: PlaybackControl::Stop,
                });
            }
            None => return Err(ControlError::Conflict("Hold sound ownership is missing")),
        }
        Ok(outcome)
    }

    pub(crate) fn pair_held(&self, root: &CallKey) -> bool {
        self.held(root)
            || self
                .participant(root, CallSide::Destination)
                .is_ok_and(|peer| self.held(&peer))
    }

    pub(crate) fn resume_pair(&mut self, root: &CallKey) -> Result<Outcome, ControlError> {
        let mut outcome = self.resume_phone(root)?;
        if let Ok(peer) = self.participant(root, CallSide::Destination) {
            outcome.append(self.resume_phone(&peer)?);
        }
        Ok(outcome)
    }
}
