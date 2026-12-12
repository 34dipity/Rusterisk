use crate::{DialForkError, Wake};

/// Each decision consumes the pending forward.
/// Only a wait returns a handle for another attempt.
///
/// ```compile_fail,E0382
/// use rusterisk_core::{ForwardAction, ForwardWait};
///
/// fn dispatch_twice(plan: ForwardWait) -> (ForwardAction, ForwardAction) {
///     let first = plan.decide(10, 2, 0, 2);
///     let second = plan.decide(11, 2, 0, 2);
///     (first, second)
/// }
/// ```
///
/// A pending forward has no duplicate handle.
///
/// ```compile_fail,E0599
/// use rusterisk_core::ForwardWait;
///
/// fn duplicate(plan: ForwardWait) -> ForwardWait {
///     plan.clone()
/// }
/// ```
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

    pub fn decide(
        self,
        now: u64,
        available: usize,
        releasing: usize,
        room: usize,
    ) -> ForwardAction {
        let ready = available >= self.required;
        if now >= self.deadline {
            ForwardAction::Congestion
        } else if ready && room >= self.required {
            ForwardAction::Ring { since: self.since }
        } else if ready || matches!(self.wake(available, releasing), Wake::At(_)) {
            ForwardAction::Wait(self)
        } else {
            ForwardAction::Congestion
        }
    }
}
