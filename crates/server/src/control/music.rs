use super::{CallKey, Control, ControlError, Effect, MediaOwner, Outcome};
use crate::storage::{MusicSelection, PreparedMusic};
use rusterisk_core::{CallState, MediaState, MediaTaskToken};

pub(super) enum MusicTask {
    Selected {
        token: MediaTaskToken,
        class: Option<String>,
        selection: Result<MusicSelection, ControlError>,
    },
    Preparing {
        token: MediaTaskToken,
        class: Option<String>,
        selection: Result<MusicSelection, ControlError>,
    },
    Running {
        token: MediaTaskToken,
        class: Option<String>,
    },
}

impl MusicTask {
    pub(super) fn token(&self) -> MediaTaskToken {
        match self {
            Self::Selected { token, .. }
            | Self::Preparing { token, .. }
            | Self::Running { token, .. } => *token,
        }
    }
}

impl Control {
    pub(crate) fn with_music(mut self, catalog: PreparedMusic) -> Result<Self, ControlError> {
        let mut settings = self.settings.get(self.settings.current())?.clone();
        settings.music_catalog = Some(catalog);
        self.publish_call_settings(settings)?;
        Ok(self)
    }

    pub(super) fn music_source_count(&self) -> usize {
        self.playbacks.len()
            + self
                .channels
                .values()
                .filter(|entry| entry.music.is_some())
                .count()
    }

    pub(super) fn next_music(
        &mut self,
        owner: &MediaOwner,
        token: MediaTaskToken,
        outcome: &mut Outcome,
    ) -> Result<bool, ControlError> {
        let MediaOwner::Channel(key) = owner else {
            return Ok(false);
        };
        let Some(entry) = self.channels.by_handle_mut(key.handle()) else {
            return Ok(false);
        };
        if !entry
            .music
            .as_ref()
            .is_some_and(|music| music.token() == token)
        {
            return Ok(false);
        }
        entry.media_tasks.start(token)?;
        let music = entry.music.take().ok_or(ControlError::Capacity)?;
        let MusicTask::Selected {
            token,
            class,
            selection,
        } = music
        else {
            entry.music = Some(music);
            return Err(ControlError::Conflict("Music selection already consumed"));
        };
        if entry.call.state() == CallState::Ringing && entry.call.media() == MediaState::Waiting {
            entry.music = Some(MusicTask::Preparing {
                token,
                class,
                selection,
            });
            outcome.effects.push(Effect::PrepareEarlyMusic {
                key: key.clone(),
                token,
            });
            return Ok(true);
        }
        entry.music = Some(MusicTask::Running { token, class });
        outcome.effects.push(Effect::StartMusic {
            key: key.clone(),
            token,
            selection,
        });
        Ok(true)
    }

    pub(super) fn early_media_prepared(
        &mut self,
        key: CallKey,
        token: MediaTaskToken,
        result: Result<(), ControlError>,
    ) -> Result<Outcome, ControlError> {
        let Some(entry) = self.channels.by_handle_mut(key.handle()).filter(|entry| {
            entry.call.generation() == key.generation
                && matches!(entry.music.as_ref(), Some(MusicTask::Preparing { token: current, .. }) if *current == token)
        }) else {
            return Ok(Outcome::empty());
        };
        if result.is_err() {
            return Ok(self
                .finish_music(&MediaOwner::Channel(key), token)?
                .unwrap_or_else(Outcome::empty));
        }
        let call = if entry.call.state() == CallState::Ringing {
            entry.call.admit_early_media()?
        } else {
            entry.call
        };
        let music = entry.music.take().ok_or(ControlError::Capacity)?;
        let MusicTask::Preparing {
            token,
            class,
            selection,
        } = music
        else {
            entry.music = Some(music);
            return Err(ControlError::Conflict(
                "Early music preparation ownership changed",
            ));
        };
        entry.call = call;
        entry.music = Some(MusicTask::Running { token, class });
        let mut outcome = Outcome::empty();
        outcome.effects.push(Effect::Gate {
            key: key.clone(),
            gate: call.audio_gate(),
            generated_audio_gate: call.generated_audio_gate(),
        });
        outcome.effects.push(Effect::StartMusic {
            key,
            token,
            selection,
        });
        Ok(outcome)
    }

    pub(super) fn owns_music(&self, owner: &MediaOwner, token: MediaTaskToken) -> bool {
        let MediaOwner::Channel(key) = owner else {
            return false;
        };
        self.channels.by_handle(key.handle()).is_some_and(|entry| {
            entry.call.generation() == key.generation
                && entry
                    .music
                    .as_ref()
                    .is_some_and(|music| music.token() == token)
        })
    }

    pub(super) fn finish_music(
        &mut self,
        owner: &MediaOwner,
        token: MediaTaskToken,
    ) -> Result<Option<Outcome>, ControlError> {
        if !self.owns_music(owner, token) {
            return Ok(None);
        }
        let MediaOwner::Channel(key) = owner else {
            return Ok(None);
        };
        let entry = self
            .channels
            .by_handle_mut(key.handle())
            .ok_or(ControlError::Capacity)?;
        if !entry.media_tasks.finish(token) {
            return Err(ControlError::Conflict("Music completion changed"));
        }
        entry.music = None;
        let mut outcome = Outcome::empty();
        self.next_playback(owner, &mut outcome)?;
        Ok(Some(outcome))
    }
}
