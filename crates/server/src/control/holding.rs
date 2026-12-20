use super::{playback::PlaybackMode, CallKey, Control, ControlError, Effect, Outcome};
use crate::media::PlaybackControl;
use rusterisk_api::SoundId;
use rusterisk_core::Call;

fn gate(key: &CallKey, call: Call) -> Effect {
    Effect::Gate {
        key: key.clone(),
        gate: call.audio_gate(),
        generated_audio_gate: call.generated_audio_gate(),
    }
}

impl Control {
    pub(crate) fn hold_phone(
        &mut self,
        phone: &CallKey,
        sound: Option<SoundId>,
    ) -> Result<Outcome, ControlError> {
        let mut outcome = Outcome::empty();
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
        let entry = self.channels.require_key_mut(phone)?;
        entry.call = entry.call.resume()?;
        outcome.effects.push(gate(phone, entry.call));
        let Some(token) = self.hold_sound(phone) else {
            return Ok(outcome);
        };
        self.play_once(token);
        outcome.effects.push(Effect::ControlPlayback {
            token,
            operation: PlaybackControl::Stop,
        });
        Ok(outcome)
    }
}
