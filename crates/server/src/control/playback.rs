use super::{CallKey, Control, ControlError, Effect, MediaOwner, Outcome};
use rusterisk_api::{ChannelId, MediaUri, SoundId};
use rusterisk_core::{MediaTaskKind, MediaTaskToken, MediaTasks};

pub(super) struct PlaybackEntry {
    owner: MediaOwner,
    sound: SoundId,
}

impl Control {
    pub(super) fn media_tasks(
        &mut self,
        owner: &MediaOwner,
    ) -> Result<&mut MediaTasks, ControlError> {
        match owner {
            MediaOwner::Channel(key) => self
                .channels
                .by_handle_mut(key.handle())
                .map(|entry| &mut entry.media_tasks)
                .ok_or(ControlError::NotFound("Channel not found")),
            MediaOwner::Bridge { id, generation } => self
                .bridges
                .get_mut(id)
                .filter(|entry| entry.token == *generation)
                .map(|entry| &mut entry.media_tasks)
                .ok_or(ControlError::NotFound("Bridge not found")),
        }
    }

    pub(crate) fn play_sound(
        &mut self,
        channel: ChannelId,
        sound: SoundId,
    ) -> Result<Outcome, ControlError> {
        let owner = MediaOwner::Channel(self.key(&channel)?);
        if self.music_source_count() >= 64 {
            return Err(ControlError::Capacity);
        }
        let token = self.media_tasks(&owner)?.reserve(MediaTaskKind::Playback)?;
        self.playbacks.insert(
            token,
            PlaybackEntry {
                owner: owner.clone(),
                sound,
            },
        );
        let mut outcome = Outcome::empty();
        self.next_playback(&owner, &mut outcome)?;
        Ok(outcome)
    }

    pub(super) fn next_playback(
        &mut self,
        owner: &MediaOwner,
        outcome: &mut Outcome,
    ) -> Result<(), ControlError> {
        let Some(token) = self.media_tasks(owner)?.next_playback() else {
            return Ok(());
        };
        if self.next_music(owner, token, outcome)? {
            return Ok(());
        }
        let playback = self
            .playbacks
            .get(&token)
            .filter(|playback| playback.owner == *owner)
            .ok_or(ControlError::Conflict("Playback ownership is missing"))?;
        let sound = playback.sound.clone();
        self.media_tasks(owner)?.start(token)?;
        outcome.effects.push(Effect::PlayMedia {
            owner: owner.clone(),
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
    ) -> Result<Outcome, ControlError> {
        if let Some(outcome) = self.finish_music(owner, token)? {
            return Ok(outcome);
        }
        let mut outcome = Outcome::empty();
        if self
            .playbacks
            .get(&token)
            .is_some_and(|playback| playback.owner == *owner)
        {
            if !self.media_tasks(owner)?.finish(token) {
                return Err(ControlError::Conflict("Playback completion changed"));
            }
            self.playbacks.remove(&token);
            self.next_playback(owner, &mut outcome)?;
        }
        Ok(outcome)
    }

    pub(super) fn end_channel_playbacks(&mut self, key: &CallKey) {
        self.playbacks.retain(
            |_, entry| !matches!(&entry.owner, MediaOwner::Channel(current) if current == key),
        );
    }
}
