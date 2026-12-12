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
pub struct DestinationWait {
    deadline: Option<u64>,
}

impl DestinationWait {
    pub fn new(now_ms: u64, timeout_seconds: u16) -> Self {
        Self {
            deadline: Some(now_ms.saturating_add(u64::from(timeout_seconds) * 1000)),
        }
    }

    pub fn wake(&self) -> Wake {
        self.deadline.map_or(Wake::Idle, Wake::At)
    }

    pub fn observe(&mut self, now_ms: u64, event: DestinationEvent) -> DestinationAction {
        let Some(deadline) = self.deadline else {
            return DestinationAction::Ignore;
        };
        let action = match event {
            DestinationEvent::Cancelled => DestinationAction::Ignore,
            DestinationEvent::Tick if now_ms < deadline => return DestinationAction::Ignore,
            DestinationEvent::Choice if now_ms < deadline => DestinationAction::Accept,
            DestinationEvent::Disconnected | DestinationEvent::Tick | DestinationEvent::Choice => {
                DestinationAction::Fallback
            }
        };
        self.deadline = None;
        action
    }
}
