use crate::{DtmfDigit, Wake};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DtmfError {
    Empty,
    Capacity,
    Timing,
    Clock,
    Unsupported,
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DtmfTiming {
    before: u32,
    between: u32,
    duration: u32,
    after: u32,
}

impl DtmfTiming {
    pub const fn before_ms(self) -> u32 {
        self.before
    }
    pub const fn between_ms(self) -> u32 {
        self.between
    }
    pub const fn duration_ms(self) -> u32 {
        self.duration
    }
    pub const fn after_ms(self) -> u32 {
        self.after
    }
    pub const fn new(
        before: u32,
        between: u32,
        duration: u32,
        after: u32,
    ) -> Result<Self, DtmfError> {
        if before > 5000 || between > 5000 || duration == 0 || duration > 5000 || after > 5000 {
            return Err(DtmfError::Timing);
        }
        Ok(Self {
            before,
            between,
            duration,
            after,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DtmfTone {
    pub digit: DtmfDigit,
    pub duration_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Pending,
    Waiting(u64),
    Completing(u64),
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DtmfSequence {
    digits: [DtmfDigit; 32],
    len: usize,
    index: usize,
    timing: DtmfTiming,
    phase: Phase,
}

impl DtmfSequence {
    pub fn new(digits: &[DtmfDigit], timing: DtmfTiming) -> Result<Self, DtmfError> {
        if digits.is_empty() {
            return Err(DtmfError::Empty);
        }
        if digits.len() > 32 {
            return Err(DtmfError::Capacity);
        }
        let mut owned = [DtmfDigit::Zero; 32];
        owned[..digits.len()].copy_from_slice(digits);
        Ok(Self {
            digits: owned,
            len: digits.len(),
            index: 0,
            timing,
            phase: Phase::Pending,
        })
    }

    pub fn cancel(&mut self) {
        self.phase = Phase::Ended;
    }

    pub fn supported_by(&self, events: u16) -> bool {
        self.digits[..self.len]
            .iter()
            .all(|digit| events & (1 << digit.event()) != 0)
    }

    #[cfg(any(test, kani))]
    pub(crate) const fn armed_at(mut self, index: usize, deadline: u64) -> Self {
        self.index = index;
        self.phase = if index == self.len {
            Phase::Completing(deadline)
        } else {
            Phase::Waiting(deadline)
        };
        self
    }

    #[cfg(kani)]
    pub(crate) fn starts_with(&self, digits: &[DtmfDigit], timing: DtmfTiming) -> bool {
        self.phase == Phase::Pending
            && self.index == 0
            && self.timing == timing
            && &self.digits[..self.len] == digits
    }

    #[cfg(kani)]
    pub(crate) fn unchanged_from(&self, earlier: &Self) -> bool {
        self.len == earlier.len
            && self.index == earlier.index
            && self.timing == earlier.timing
            && self.phase == earlier.phase
            && self.digits[..self.len] == earlier.digits[..earlier.len]
    }

    pub const fn finished(&self) -> bool {
        matches!(self.phase, Phase::Ended)
    }

    pub const fn wake(&self) -> Wake {
        match self.phase {
            Phase::Pending => Wake::Now,
            Phase::Waiting(deadline) | Phase::Completing(deadline) => Wake::At(deadline),
            Phase::Ended => Wake::Idle,
        }
    }

    pub fn advance(&mut self, now: u64) -> Result<Option<DtmfTone>, DtmfError> {
        let phase = match self.phase {
            Phase::Pending => Phase::Waiting(
                now.checked_add(u64::from(self.timing.before))
                    .ok_or(DtmfError::Clock)?,
            ),
            Phase::Waiting(deadline) => Phase::Waiting(deadline),
            Phase::Completing(deadline) if now >= deadline => Phase::Ended,
            Phase::Completing(deadline) => Phase::Completing(deadline),
            Phase::Ended => Phase::Ended,
        };
        if let Phase::Waiting(deadline) = phase {
            if now >= deadline {
                let pause = if self.index + 1 == self.len {
                    self.timing.after
                } else {
                    self.timing.between
                };
                let deadline = now
                    .checked_add(u64::from(self.timing.duration) + u64::from(pause))
                    .ok_or(DtmfError::Clock)?;
                let tone = DtmfTone {
                    digit: self.digits[self.index],
                    duration_ms: self.timing.duration,
                };
                self.index += 1;
                self.phase = if self.index == self.len {
                    Phase::Completing(deadline)
                } else {
                    Phase::Waiting(deadline)
                };
                return Ok(Some(tone));
            }
        }
        self.phase = phase;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::{DtmfDigit, DtmfError, DtmfSequence, DtmfTiming};

    #[test]
    fn each_armed_position_matches_the_schedule_reached_by_sending_keys() -> Result<(), DtmfError> {
        let mut digits = [DtmfDigit::Zero; 32];
        for (index, digit) in digits.iter_mut().enumerate() {
            *digit = DtmfDigit::from_event((index % 16) as u8).ok_or(DtmfError::Unsupported)?;
        }
        let timing = DtmfTiming::new(10, 30, 25, 40)?;
        for len in 1..=digits.len() {
            let original = DtmfSequence::new(&digits[..len], timing)?;
            let mut sending = original;
            assert_eq!(sending.advance(7)?, None);
            let mut due = 17;
            for (position, &key) in digits[..len].iter().enumerate() {
                assert_eq!(sending, original.armed_at(position, due));
                assert_eq!(sending.advance(due)?.map(|tone| tone.digit), Some(key));
                due += 25 + if position + 1 == len { 40 } else { 30 };
            }
            assert_eq!(sending, original.armed_at(len, due));
            assert_eq!(sending.advance(due)?, None);
            assert!(sending.finished());
        }
        Ok(())
    }
}
