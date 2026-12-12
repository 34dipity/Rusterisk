use super::{CallKey, Control, ControlError, Effect, MediaOwner, Outcome};
use crate::media::RecordingEnd;
use rusterisk_api::ChannelId;
use rusterisk_core::{CallHandle, MediaTaskKind, MediaTaskToken};

#[derive(Clone, Copy)]
enum Phase {
    Pending,
    Active,
    Ending(RecordingEnd),
}

pub(super) struct RecordingEntry {
    owner: MediaOwner,
    recipient: CallHandle,
    root: CallKey,
    token: MediaTaskToken,
    name: ChannelId,
    phase: Phase,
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
        if matches!(entry.phase, Phase::Ending(_)) {
            return Ok(Outcome::empty());
        }
        let name = entry.name.clone();
        self.end_recording(&name, RecordingEnd::Cancel)
    }

    pub(super) fn has_pending_recording(&self, root: &CallKey) -> bool {
        self.recordings
            .values()
            .any(|entry| entry.root == *root && matches!(entry.phase, Phase::Pending))
    }

    pub(crate) fn recording_call(
        &self,
        owner: &MediaOwner,
        token: MediaTaskToken,
    ) -> Option<(CallHandle, &ChannelId)> {
        self.recordings.values().find_map(|entry| {
            if entry.owner != *owner
                || entry.token != token
                || !matches!(
                    entry.phase,
                    Phase::Active | Phase::Ending(RecordingEnd::Finish)
                )
            {
                return None;
            }
            Some((entry.recipient, &entry.name))
        })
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
            recipient,
            root: root.clone(),
            owner: owner.clone(),
            token,
            name: name.clone(),
            phase: Phase::Pending,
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
        if result.is_err() {
            if self.recording_call(owner, token).is_some() {
                return Ok(Outcome::empty());
            }
            return self.finish_recording(owner, token, false);
        }
        if let Some(entry) = self
            .recordings
            .values_mut()
            .find(|entry| entry.owner == *owner && entry.token == token)
        {
            if matches!(entry.phase, Phase::Pending) {
                entry.phase = Phase::Active;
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
        if matches!(entry.phase, Phase::Ending(_))
            || matches!((entry.phase, mode), (Phase::Pending, RecordingEnd::Finish))
        {
            return Err(ControlError::Conflict("Recording not in session"));
        }
        entry.phase = Phase::Ending(mode);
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
            if matches!(entry.phase, Phase::Active) {
                entry.phase = Phase::Ending(RecordingEnd::Finish);
            }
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
        if matches!(
            entry.phase,
            Phase::Active | Phase::Ending(RecordingEnd::Finish)
        ) {
            outcome.updates.push(super::CallUpdate::RecordingFinished {
                recipient: entry.recipient,
                name,
                stored,
            });
        }
        Ok(outcome)
    }
}
