use super::{CallKey, Control, ControlError, Effect, MediaOwner, Outcome};
use crate::media::RecordingEnd;
use rusterisk_api::ChannelId;
use rusterisk_core::{CallHandle, MediaTaskKind, MediaTaskToken, RecordingSession};

pub(super) struct RecordingEntry {
    owner: MediaOwner,
    root: CallKey,
    token: MediaTaskToken,
    name: ChannelId,
    session: RecordingSession,
}

impl Control {
    pub(crate) fn cancel_recording_admission(
        &mut self,
        owner: &MediaOwner,
        token: MediaTaskToken,
    ) -> Result<Outcome, ControlError> {
        let Some(entry) = self
            .recordings
            .values()
            .find(|entry| entry.owner == *owner && entry.token == token)
        else {
            return Ok(Outcome::empty());
        };
        if entry.session.ending() {
            return Ok(Outcome::empty());
        }
        let name = entry.name.clone();
        self.end_recording(&name, RecordingEnd::Cancel)
    }

    pub(super) fn has_pending_recording(&self, root: &CallKey) -> bool {
        self.recordings
            .values()
            .any(|entry| entry.root == *root && entry.session.pending())
    }

    pub(crate) fn record_pair(
        &mut self,
        root: &CallKey,
        recipient: CallHandle,
        name: ChannelId,
    ) -> Result<Outcome, ControlError> {
        let generation = self
            .talking_bridge(root)
            .ok_or(ControlError::Conflict("Call has no answering phone"))?;
        if self.recordings.contains_key(&name) {
            return Err(ControlError::Conflict("Recording already exists"));
        }
        if self.recordings.len() >= 64 {
            return Err(ControlError::Capacity);
        }
        let tasks = self.media_tasks(root)?;
        let token = tasks.reserve(MediaTaskKind::Recording)?;
        tasks.start(token)?;
        let owner = MediaOwner::Bridge {
            id: root.id.clone(),
            generation,
        };
        let entry = RecordingEntry {
            root: root.clone(),
            owner: owner.clone(),
            token,
            name: name.clone(),
            session: RecordingSession::new(recipient),
        };
        let mut outcome = Outcome::empty();
        outcome.effects.push(Effect::RecordMedia {
            owner,
            token,
            name: name.clone(),
            options: Default::default(),
        });
        self.recordings.insert(name, entry);
        Ok(outcome)
    }

    pub(crate) fn stop_recording_pair(
        &mut self,
        root: &CallKey,
        name: &ChannelId,
    ) -> Result<Outcome, ControlError> {
        let live = self.talking_bridge(root);
        let matches = self.recordings.get(name).is_some_and(|entry| {
            &entry.root == root
                && matches!(&entry.owner, MediaOwner::Bridge { generation, .. } if live == Some(*generation))
        });
        if !matches {
            return Err(ControlError::NotFound("Recording not found"));
        }
        self.end_recording(name, RecordingEnd::Finish)
    }

    pub(super) fn recording_admitted(
        &mut self,
        owner: &MediaOwner,
        token: MediaTaskToken,
        result: Result<(), ControlError>,
    ) -> Result<Outcome, ControlError> {
        if let Some(entry) = self
            .recordings
            .values_mut()
            .find(|entry| entry.owner == *owner && entry.token == token)
        {
            if result.is_ok() {
                entry.session.admit();
            } else if entry.session.accepts_refusal() {
                return self.finish_recording(owner, token, false);
            }
        }
        Ok(Outcome::empty())
    }

    pub(super) fn end_recording(
        &mut self,
        name: &ChannelId,
        mode: RecordingEnd,
    ) -> Result<Outcome, ControlError> {
        let entry = self
            .recordings
            .get_mut(name)
            .ok_or(ControlError::NotFound("Recording not found"))?;
        if !entry.session.end(mode) {
            return Err(ControlError::Conflict("Recording not in session"));
        }
        let mut outcome = Outcome::empty();
        outcome.effects.push(Effect::EndRecording {
            owner: entry.owner.clone(),
            token: entry.token,
            mode,
        });
        Ok(outcome)
    }

    pub(super) fn finish_call_recordings(&mut self, key: &CallKey) {
        for entry in self
            .recordings
            .values_mut()
            .filter(|entry| entry.root == *key)
        {
            entry.session.release();
        }
    }

    pub(super) fn finish_recording(
        &mut self,
        owner: &MediaOwner,
        token: MediaTaskToken,
        stored: bool,
    ) -> Result<Outcome, ControlError> {
        let Some((name, root)) = self.recordings.values().find_map(|entry| {
            (entry.owner == *owner && entry.token == token)
                .then(|| (entry.name.clone(), entry.root.clone()))
        }) else {
            return Ok(Outcome::empty());
        };
        match self.media_tasks(&root) {
            Ok(tasks) => {
                if !tasks.finish(token) {
                    return Err(ControlError::Conflict("Recording completion changed"));
                }
            }
            Err(ControlError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
        let entry = self
            .recordings
            .remove(&name)
            .ok_or(ControlError::NotFound("Recording not found"))?;
        let mut outcome = Outcome::empty();
        if let Some(recipient) = entry.session.finish() {
            outcome.updates.push(super::CallUpdate::RecordingFinished {
                recipient,
                name,
                stored,
            });
        }
        Ok(outcome)
    }
}
