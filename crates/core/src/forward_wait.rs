use crate::{DialForkError, Wake};

#[derive(Debug)]
pub struct ForwardWait {
    required: usize,
    since: u64,
    deadline: u64,
}

#[must_use]
#[derive(Debug)]
pub enum ForwardAction {
    Wait(ForwardWait),
    Ring { since: u64 },
    Congestion,
}

impl ForwardWait {
    pub fn new(required: usize, since: u64, timeout_seconds: u16) -> Result<Self, DialForkError> {
        if !(1..=16).contains(&required) {
            return Err(DialForkError::Capacity);
        }
        let deadline = since
            .checked_add(u64::from(timeout_seconds) * 1000)
            .ok_or(DialForkError::Clock)?;
        Ok(Self {
            required,
            since,
            deadline,
        })
    }

    pub const fn required(&self) -> usize {
        self.required
    }

    pub const fn wake(&self, available: usize, releasing: usize) -> Wake {
        let missing = self.required.saturating_sub(available);
        if missing > 0 && missing <= releasing {
            Wake::At(self.deadline)
        } else {
            Wake::Now
        }
    }

    pub fn decide(self, now: u64, available: usize, releasing: usize) -> ForwardAction {
        if now >= self.deadline {
            ForwardAction::Congestion
        } else if available >= self.required {
            ForwardAction::Ring { since: self.since }
        } else if matches!(self.wake(available, releasing), Wake::At(_)) {
            ForwardAction::Wait(self)
        } else {
            ForwardAction::Congestion
        }
    }
}
