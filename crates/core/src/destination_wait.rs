use crate::Wake;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestinationEvent {
    Tick,
    Choice,
    Disconnected,
    Cancelled,
}

#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestinationAction {
    Ignore,
    Accept,
    Fallback,
}

#[derive(Debug)]
enum Decision {
    Waiting { deadline: u64 },
    FallbackQueued { since: u64 },
    Complete,
}

#[derive(Debug)]
pub struct DestinationWait {
    decision: Decision,
}

impl DestinationWait {
    pub fn new(now_ms: u64, timeout_seconds: u16) -> Self {
        let deadline = now_ms.saturating_add(u64::from(timeout_seconds) * 1000);
        Self {
            decision: Decision::Waiting { deadline },
        }
    }

    pub fn wake(&self) -> Wake {
        self.wake_for_stream(true, false)
    }

    pub const fn wake_for_stream(&self, connected: bool, admissions_paused: bool) -> Wake {
        match self.decision {
            Decision::Waiting { .. } if !connected => Wake::Now,
            Decision::Waiting { deadline } => Wake::At(deadline),
            Decision::FallbackQueued { .. } if admissions_paused => Wake::Idle,
            Decision::FallbackQueued { .. } => Wake::Now,
            Decision::Complete => Wake::Idle,
        }
    }

    pub fn fallback_time(&self, now_ms: u64, connected: bool) -> Option<u64> {
        match self.decision {
            Decision::Waiting { deadline } if !connected || now_ms >= deadline => {
                Some(now_ms.min(deadline))
            }
            Decision::FallbackQueued { since } => Some(since),
            Decision::Waiting { .. } | Decision::Complete => None,
        }
    }

    pub fn queue_fallback_if_due(&mut self, now_ms: u64, connected: bool) -> bool {
        if let Decision::Waiting { deadline } = self.decision {
            if !connected || now_ms >= deadline {
                self.decision = Decision::FallbackQueued {
                    since: now_ms.min(deadline),
                };
            }
        }
        self.fallback_queued()
    }

    /// Returns true only when the stream closure queues a new fallback.
    #[must_use]
    pub fn queue_for_closed_stream<App: Eq>(&mut self, now_ms: u64, app: App, closed: App) -> bool {
        app == closed && !self.fallback_queued() && self.queue_fallback_if_due(now_ms, false)
    }

    pub const fn fallback_queued(&self) -> bool {
        matches!(self.decision, Decision::FallbackQueued { .. })
    }

    pub fn take_fallback(&mut self) -> Option<u64> {
        let Decision::FallbackQueued { since } = self.decision else {
            return None;
        };
        self.decision = Decision::Complete;
        Some(since)
    }

    pub fn observe(&mut self, now_ms: u64, event: DestinationEvent) -> DestinationAction {
        let action = match event {
            DestinationEvent::Cancelled => DestinationAction::Ignore,
            _ if self.queue_fallback_if_due(now_ms, event != DestinationEvent::Disconnected) => {
                DestinationAction::Fallback
            }
            DestinationEvent::Choice if matches!(self.decision, Decision::Waiting { .. }) => {
                DestinationAction::Accept
            }
            DestinationEvent::Tick | DestinationEvent::Disconnected | DestinationEvent::Choice => {
                return DestinationAction::Ignore;
            }
        };
        self.decision = Decision::Complete;
        action
    }
}
