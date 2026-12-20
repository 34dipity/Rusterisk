use super::{CallKey, Control, ControlError, Effect, MediaOwner, Outcome, PlaybackCompletion};
use rusterisk_api::{ChannelId, MediaUri, SoundId};
use rusterisk_core::{MediaTaskKind, MediaTaskToken, MediaTasks};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PlaybackMode {
    Once,
    WhileHeld,
}

pub(super) struct PlaybackEntry {
    owner: CallKey,
    sound: SoundId,
    mode: PlaybackMode,
}

impl Control {
    pub(super) fn media_tasks(&mut self, key: &CallKey) -> Result<&mut MediaTasks, ControlError> {
        self.channels
            .by_key_mut(key)
            .map(|entry| &mut entry.media_tasks)
            .ok_or(ControlError::NotFound("Channel not found"))
    }

    pub(crate) fn play_sound(
        &mut self,
        channel: ChannelId,
        sound: SoundId,
    ) -> Result<Outcome, ControlError> {
        let owner = self.key(&channel)?;
        if self.held(&owner) {
            return Err(ControlError::Conflict("Phone is on hold"));
        }
        self.queue_playback(&owner, sound, PlaybackMode::Once)?;
        let mut outcome = Outcome::empty();
        self.next_playback(&owner, &mut outcome)?;
        Ok(outcome)
    }

    pub(super) fn queue_playback(
        &mut self,
        owner: &CallKey,
        sound: SoundId,
        mode: PlaybackMode,
    ) -> Result<(), ControlError> {
        if self.playbacks.len() >= 64 {
            return Err(ControlError::Capacity);
        }
        let token = self.media_tasks(owner)?.reserve(MediaTaskKind::Playback)?;
        self.playbacks.insert(
            token,
            PlaybackEntry {
                owner: owner.clone(),
                sound,
                mode,
            },
        );
        Ok(())
    }

    pub(super) fn hold_sound(&self, phone: &CallKey) -> Option<MediaTaskToken> {
        self.playbacks
            .iter()
            .find(|(_, entry)| entry.owner == *phone && entry.mode == PlaybackMode::WhileHeld)
            .map(|(token, _)| *token)
    }

    pub(super) fn play_once(&mut self, token: MediaTaskToken) {
        if let Some(entry) = self.playbacks.get_mut(&token) {
            entry.mode = PlaybackMode::Once;
        }
    }

    pub(super) fn forget_playback(
        &mut self,
        phone: &CallKey,
        token: MediaTaskToken,
    ) -> Result<(), ControlError> {
        if !self.media_tasks(phone)?.finish(token) {
            return Err(ControlError::Conflict("Playback ownership changed"));
        }
        self.playbacks.remove(&token);
        Ok(())
    }

    pub(super) fn next_playback(
        &mut self,
        owner: &CallKey,
        outcome: &mut Outcome,
    ) -> Result<(), ControlError> {
        let Some(token) = self.media_tasks(owner)?.next_playback() else {
            return Ok(());
        };
        let playback = self
            .playbacks
            .get(&token)
            .filter(|playback| playback.owner == *owner)
            .ok_or(ControlError::Conflict("Playback ownership is missing"))?;
        let sound = playback.sound.clone();
        self.media_tasks(owner)?.start(token)?;
        outcome.effects.push(Effect::PlayMedia {
            owner: MediaOwner::Channel(owner.clone()),
            token,
            media: MediaUri::Sound(sound),
            language: "en".into(),
            options: Default::default(),
        });
        Ok(())
    }

    pub(super) fn finish_playback(
        &mut self,
        owner: &MediaOwner,
        token: MediaTaskToken,
        completion: PlaybackCompletion,
    ) -> Result<Outcome, ControlError> {
        let mut outcome = Outcome::empty();
        let MediaOwner::Channel(owner) = owner else {
            return Ok(outcome);
        };
        let Some(finished) = self
            .playbacks
            .get(&token)
            .filter(|playback| playback.owner == *owner)
        else {
            return Ok(outcome);
        };
        // A sound that failed once would fail at once again, so the hold continues in silence.
        let repeated = (finished.mode == PlaybackMode::WhileHeld
            && completion == PlaybackCompletion::Completed)
            .then(|| finished.sound.clone());
        self.forget_playback(owner, token)?;
        if let Some(sound) = repeated {
            self.queue_playback(owner, sound, PlaybackMode::WhileHeld)?;
        }
        self.next_playback(owner, &mut outcome)?;
        Ok(outcome)
    }

    pub(super) fn end_channel_playbacks(&mut self, key: &CallKey) {
        self.playbacks.retain(|_, entry| entry.owner != *key);
    }
}
