use crate::storage::{RecordingBatch, RecordingSink, WorkerError};
use crate::CallKey;
use rusterisk_api::{RecordingOptions, RecordingTermination};
pub use rusterisk_core::RecordingEnd;
use rusterisk_core::{
    DtmfDigit, MediaTaskToken, RecordingClock, RecordingControl, RecordingGate, RecordingStopKey,
    RecordingTail,
};
use rusterisk_media::{Frame, MediaError};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio::time::Instant;

pub type RecordingPrompt = oneshot::Receiver<Result<(), MediaError>>;

#[derive(Clone, PartialEq, Eq)]
pub enum RecordingTarget {
    Channel(CallKey),
    Bridge(u64),
}

enum Finalization {
    Finish,
    Trimmed(u64),
    Cancel,
}

enum RecordingWrite {
    Continue,
    SilenceLimit,
}

enum RecordingTick {
    Continue,
    DurationLimit,
    PromptFailed,
}

enum Stage {
    Prompt(RecordingPrompt),
    Capturing,
}

struct Capture {
    target: RecordingTarget,
    source: Source,
    requested: Instant,
    tail: RecordingTail,
    completed: oneshot::Sender<Result<(), WorkerError>>,
}

enum Source {
    Waiting,
    Attached {
        sink: RecordingSink,
        gate: RecordingGate,
        clock: RecordingClock,
        updated: Instant,
        stop_key: RecordingStopKey,
        stage: Stage,
    },
}

impl Capture {
    fn after_limit(&self) -> Finalization {
        Finalization::Trimmed(self.tail.trim_milliseconds())
    }

    fn tick(&mut self, now: Instant) -> RecordingTick {
        match &mut self.source {
            Source::Waiting => RecordingTick::Continue,
            Source::Attached {
                gate,
                clock,
                updated,
                stage,
                ..
            } => {
                let now = now.max(*updated);
                if let Stage::Prompt(completed) = stage {
                    match completed.try_recv() {
                        Ok(Ok(())) => {
                            *stage = Stage::Capturing;
                            *updated = now;
                        }
                        Ok(Err(error)) => {
                            tracing::warn!(%error, "recording prompt failed");
                            return RecordingTick::PromptFailed;
                        }
                        Err(oneshot::error::TryRecvError::Closed) => {
                            return RecordingTick::PromptFailed
                        }
                        Err(oneshot::error::TryRecvError::Empty) => return RecordingTick::Continue,
                    }
                }
                let expired = match gate {
                    RecordingGate::Paused | RecordingGate::PausedSilent => {
                        *updated = now;
                        clock.advance(0, *gate)
                    }
                    RecordingGate::Open | RecordingGate::Silent => {
                        let elapsed = u64::try_from(now.duration_since(*updated).as_millis())
                            .unwrap_or(u64::MAX);
                        *updated += Duration::from_millis(elapsed);
                        clock.advance(elapsed, *gate)
                    }
                };
                if expired {
                    RecordingTick::DurationLimit
                } else {
                    RecordingTick::Continue
                }
            }
        }
    }

    fn write(
        &mut self,
        frame: Frame,
        batch: &mut RecordingBatch,
    ) -> Result<RecordingWrite, WorkerError> {
        match &mut self.source {
            Source::Waiting => Ok(RecordingWrite::Continue),
            Source::Attached {
                stage: Stage::Prompt(_),
                ..
            } => Ok(RecordingWrite::Continue),
            Source::Attached {
                sink,
                gate,
                stage: Stage::Capturing,
                ..
            } => {
                let frame = frame
                    .resample(RecordingTail::RATE_HZ)
                    .map_err(|error| WorkerError::Storage(error.into()))?;
                let magnitude = frame
                    .samples()
                    .iter()
                    .map(|sample| u64::from(sample.unsigned_abs()))
                    .sum::<u64>()
                    / frame.samples().len() as u64;
                match gate {
                    RecordingGate::Open => sink.write_in_batch(frame, batch)?,
                    RecordingGate::Silent => {
                        let silence = Frame::new(
                            &[0; rusterisk_media::MAX_SAMPLES][..frame.samples().len()],
                            frame.rate(),
                        )
                        .map_err(|error| WorkerError::Storage(error.into()))?;
                        sink.write_in_batch(silence, batch)?;
                    }
                    RecordingGate::Paused | RecordingGate::PausedSilent => {}
                }
                Ok(
                    if self
                        .tail
                        .observe(frame.samples().len() as u64, magnitude < 128, *gate)
                    {
                        RecordingWrite::SilenceLimit
                    } else {
                        RecordingWrite::Continue
                    },
                )
            }
        }
    }
}

pub(super) struct Recordings {
    batch: RecordingBatch,
    captures: BTreeMap<MediaTaskToken, Capture>,
    pub workers: JoinSet<()>,
}

impl Recordings {
    pub fn new() -> Self {
        Self {
            batch: RecordingBatch::default(),
            captures: BTreeMap::new(),
            workers: JoinSet::new(),
        }
    }

    pub fn needs_frames(&self) -> bool {
        !self.captures.is_empty()
    }

    pub fn records_bridge(&self, id: u64) -> bool {
        self.captures
            .values()
            .any(|capture| capture.target == RecordingTarget::Bridge(id))
    }

    pub fn reserve(
        &mut self,
        token: MediaTaskToken,
        target: RecordingTarget,
        completed: oneshot::Sender<Result<(), WorkerError>>,
    ) -> Result<(), MediaError> {
        if completed.is_closed() {
            return Err(MediaError::UnknownStream);
        }
        if self.captures.len() + self.workers.len() >= 64 {
            return Err(MediaError::Capacity);
        }
        if self.captures.contains_key(&token)
            || self
                .captures
                .values()
                .any(|capture| capture.target == target)
        {
            return Err(MediaError::InvalidRoute);
        }
        self.captures.insert(
            token,
            Capture {
                target,
                source: Source::Waiting,
                requested: Instant::now(),
                tail: RecordingTail::new(0),
                completed,
            },
        );
        Ok(())
    }

    pub fn attach(
        &mut self,
        token: MediaTaskToken,
        sink: RecordingSink,
        options: RecordingOptions,
        prompt: Option<RecordingPrompt>,
    ) -> Result<(), MediaError> {
        self.attach_options_at(token, sink, options, prompt, Instant::now())
    }

    fn attach_options_at(
        &mut self,
        token: MediaTaskToken,
        sink: RecordingSink,
        options: RecordingOptions,
        prompt: Option<RecordingPrompt>,
        now: Instant,
    ) -> Result<(), MediaError> {
        if options.beep != prompt.is_some() {
            return Err(MediaError::InvalidRoute);
        }
        let capture = self.captures.get(&token).ok_or(MediaError::UnknownStream)?;
        if matches!(capture.source, Source::Waiting)
            && now.saturating_duration_since(capture.requested) >= Duration::from_secs(5)
        {
            self.expire(token);
            return Err(MediaError::Transport("Recording file timed out".into()));
        }
        let capture = self
            .captures
            .get_mut(&token)
            .ok_or(MediaError::UnknownStream)?;
        match capture.source {
            Source::Waiting => {
                capture.tail = RecordingTail::new(options.max_silence_seconds.seconds());
                capture.source = Source::Attached {
                    sink,
                    stage: match prompt {
                        Some(completed) => Stage::Prompt(completed),
                        None => Stage::Capturing,
                    },
                    gate: RecordingGate::Open,
                    clock: RecordingClock::new(options.max_duration_seconds.seconds()),
                    updated: now,
                    stop_key: match options.terminate_on {
                        RecordingTermination::None => RecordingStopKey::None,
                        RecordingTermination::Any => RecordingStopKey::Any,
                        RecordingTermination::Star => RecordingStopKey::Star,
                        RecordingTermination::Hash => RecordingStopKey::Hash,
                    },
                };
                Ok(())
            }
            Source::Attached { .. } => Err(MediaError::InvalidRoute),
        }
    }

    fn expire(&mut self, token: MediaTaskToken) {
        if let Some(capture) = self.captures.remove(&token) {
            if capture.completed.send(Err(WorkerError::Timeout)).is_err() {
                tracing::debug!(?token, "expired recording receiver disconnected");
            }
        }
    }

    pub fn control(
        &mut self,
        token: MediaTaskToken,
        operation: RecordingControl,
    ) -> Result<(), MediaError> {
        self.control_at(token, operation, Instant::now())
    }

    fn control_at(
        &mut self,
        token: MediaTaskToken,
        operation: RecordingControl,
        now: Instant,
    ) -> Result<(), MediaError> {
        let capture = self
            .captures
            .get_mut(&token)
            .ok_or(MediaError::UnknownStream)?;
        match capture.tick(now) {
            RecordingTick::Continue => {}
            RecordingTick::DurationLimit => {
                let mode = capture.after_limit();
                self.finalize(token, mode);
                return Err(MediaError::UnknownStream);
            }
            RecordingTick::PromptFailed => {
                self.finalize(token, Finalization::Cancel);
                return Err(MediaError::UnknownStream);
            }
        }
        match &mut capture.source {
            Source::Waiting => Err(MediaError::InvalidRoute),
            Source::Attached { gate, .. } => {
                *gate = gate.apply(operation);
                Ok(())
            }
        }
    }

    pub fn received_digit(&mut self, key: &CallKey, bridge: Option<u64>, digit: DtmfDigit) {
        let completed = self
            .captures
            .iter()
            .filter_map(|(token, capture)| {
                let accepts = match &capture.source {
                    Source::Waiting => false,
                    Source::Attached {
                        stage: Stage::Prompt(_),
                        ..
                    } => false,
                    Source::Attached {
                        stop_key,
                        stage: Stage::Capturing,
                        ..
                    } => stop_key.accepts(digit),
                };
                let matches = match &capture.target {
                    RecordingTarget::Channel(channel) => channel == key,
                    RecordingTarget::Bridge(generation) => Some(*generation) == bridge,
                };
                (accepts && matches).then(|| (*token, capture.after_limit()))
            })
            .collect::<Vec<_>>();
        for (token, mode) in completed {
            self.finalize(token, mode);
        }
    }

    pub fn end(&mut self, token: MediaTaskToken, mode: RecordingEnd) {
        self.finalize(
            token,
            match mode {
                RecordingEnd::Finish => Finalization::Finish,
                RecordingEnd::Cancel => Finalization::Cancel,
            },
        );
    }

    fn finalize(&mut self, token: MediaTaskToken, mode: Finalization) {
        if let Some(capture) = self.captures.remove(&token) {
            let Source::Attached { sink, stage, .. } = capture.source else {
                if capture.completed.send(Ok(())).is_err() {
                    tracing::debug!(?token, "pending recording receiver disconnected");
                }
                return;
            };
            drop(stage);
            self.workers.spawn(async move {
                let result = match mode {
                    Finalization::Finish => sink.finish().await,
                    Finalization::Trimmed(milliseconds) => {
                        sink.finish_with_tail_trim(milliseconds).await
                    }
                    Finalization::Cancel => sink.cancel().await,
                };
                if let Err(error) = &result {
                    tracing::warn!(?token, %error, "recording ended with an error");
                }
                if capture.completed.send(result).is_err() {
                    tracing::debug!(?token, "recording result receiver disconnected");
                }
            });
        }
    }

    pub fn release(&mut self, key: &CallKey) {
        let tokens = self
            .captures
            .iter()
            .filter_map(|(token, capture)| {
                (capture.target == RecordingTarget::Channel(key.clone())).then_some(*token)
            })
            .collect::<Vec<_>>();
        for token in tokens {
            self.end(token, RecordingEnd::Finish);
        }
    }

    pub fn release_bridge(&mut self, id: u64) {
        let tokens = self
            .captures
            .iter()
            .filter_map(|(token, capture)| {
                (capture.target == RecordingTarget::Bridge(id)).then_some(*token)
            })
            .collect::<Vec<_>>();
        for token in tokens {
            self.end(token, RecordingEnd::Finish);
        }
    }

    pub fn channel(&mut self, key: &CallKey, frame: &Frame) {
        let mut finished = Vec::new();
        for (token, capture) in &mut self.captures {
            if matches!(&capture.target, RecordingTarget::Channel(target) if target == key) {
                match capture.write(*frame, &mut self.batch) {
                    Ok(RecordingWrite::Continue) => {}
                    Ok(RecordingWrite::SilenceLimit) => {
                        finished.push((*token, capture.after_limit()))
                    }
                    Err(error) => {
                        tracing::warn!(?token, %error, "recording audio refused");
                        finished.push((*token, Finalization::Finish));
                    }
                }
            }
        }
        for (token, mode) in finished {
            self.finalize(token, mode);
        }
    }

    pub fn bridges(&mut self, frames: &[(u64, Frame)]) -> Result<(), MediaError> {
        if self.captures.is_empty() {
            self.batch.flush();
            return Ok(());
        }
        self.bridges_at(frames, Instant::now())
    }

    fn bridges_at(&mut self, frames: &[(u64, Frame)], now: Instant) -> Result<(), MediaError> {
        let silence = Frame::new(&[0; 960], 48000)?;
        let mut finished = Vec::new();
        let mut expired = Vec::new();
        for (token, capture) in &mut self.captures {
            if capture.completed.is_closed() {
                finished.push((*token, Finalization::Cancel));
                continue;
            }
            match capture.tick(now) {
                RecordingTick::Continue => {}
                RecordingTick::DurationLimit => {
                    finished.push((*token, capture.after_limit()));
                    continue;
                }
                RecordingTick::PromptFailed => {
                    finished.push((*token, Finalization::Cancel));
                    continue;
                }
            }
            if let RecordingTarget::Bridge(id) = capture.target {
                let frame = frames
                    .iter()
                    .find_map(|(bridge, frame)| (*bridge == id).then_some(*frame))
                    .unwrap_or(silence);
                match capture.write(frame, &mut self.batch) {
                    Ok(RecordingWrite::Continue) => {}
                    Ok(RecordingWrite::SilenceLimit) => {
                        finished.push((*token, capture.after_limit()))
                    }
                    Err(error) => {
                        tracing::warn!(?token, %error, "bridge recording audio refused");
                        finished.push((*token, Finalization::Finish));
                    }
                }
            }
            if matches!(capture.source, Source::Waiting)
                && now.saturating_duration_since(capture.requested) >= Duration::from_secs(5)
            {
                expired.push(*token);
            }
        }
        for token in expired {
            self.expire(token);
        }
        for (token, mode) in finished {
            self.finalize(token, mode);
        }
        self.batch.flush();
        Ok(())
    }

    pub async fn close(&mut self) -> Result<(), MediaError> {
        let tokens = self.captures.keys().copied().collect::<Vec<_>>();
        for token in tokens {
            self.end(token, RecordingEnd::Finish);
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !self.workers.is_empty() {
            match tokio::time::timeout_at(deadline, self.workers.join_next()).await {
                Ok(Some(Ok(()))) | Ok(None) => {}
                Ok(Some(Err(error))) => return Err(MediaError::Transport(error.to_string())),
                Err(error) => {
                    self.workers.abort_all();
                    while let Some(result) = self.workers.join_next().await {
                        match result {
                            Ok(()) => {}
                            Err(error) => {
                                tracing::debug!(%error, "recording task cancelled during shutdown")
                            }
                        }
                    }
                    return Err(MediaError::Transport(error.to_string()));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
