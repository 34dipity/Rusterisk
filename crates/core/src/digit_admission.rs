use crate::{CallHandle, DtmfDigit, DtmfError, DtmfSequence, DtmfTiming};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DtmfToken {
    call: Option<CallHandle>,
    sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DtmfCommand {
    pub token: DtmfToken,
    pub sequence: DtmfSequence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Admission {
    Ready(u16),
    Ended,
}

pub struct DtmfOutbox {
    state: Admission,
    call: Option<CallHandle>,
    sequences: [Option<u64>; 8],
    issued: u64,
}

impl DtmfOutbox {
    /// Creates a standalone outbox for a single sender.
    pub const fn new(events: u16) -> Result<Self, DtmfError> {
        Self::with_call(None, events)
    }

    /// Binds completions to the lifetime of a single call.
    pub const fn for_call(call: CallHandle, events: u16) -> Result<Self, DtmfError> {
        Self::with_call(Some(call), events)
    }

    const fn with_call(call: Option<CallHandle>, events: u16) -> Result<Self, DtmfError> {
        if events == 0 {
            return Err(DtmfError::Unsupported);
        }
        Ok(Self {
            state: Admission::Ready(events),
            call,
            sequences: [None; 8],
            issued: 0,
        })
    }

    pub fn admit(
        &mut self,
        digits: &[DtmfDigit],
        timing: DtmfTiming,
    ) -> Result<DtmfCommand, DtmfError> {
        let events = match self.state {
            Admission::Ready(events) => events,
            Admission::Ended => return Err(DtmfError::Ended),
        };
        let sequence = DtmfSequence::new(digits, timing)?;
        if !sequence.supported_by(events) {
            return Err(DtmfError::Unsupported);
        }
        let slot = self
            .sequences
            .iter()
            .position(Option::is_none)
            .ok_or(DtmfError::Capacity)?;
        let issued = self.issued.checked_add(1).ok_or(DtmfError::Capacity)?;
        let token = DtmfToken {
            call: self.call,
            sequence: issued,
        };
        self.sequences[slot] = Some(issued);
        self.issued = issued;
        Ok(DtmfCommand { token, sequence })
    }

    pub fn finish(&mut self, token: DtmfToken) -> bool {
        if token.call != self.call {
            return false;
        }
        if let Some(slot) = self
            .sequences
            .iter_mut()
            .find(|slot| **slot == Some(token.sequence))
        {
            *slot = None;
            true
        } else {
            false
        }
    }

    pub fn cancel(&mut self) {
        self.state = Admission::Ended;
        self.sequences.fill(None);
    }
}

impl DtmfOutbox {
    #[cfg(any(test, kani))]
    pub(crate) const fn after_completions(
        call: Option<CallHandle>,
        events: u16,
        issued: u64,
    ) -> Result<Self, DtmfError> {
        match Self::with_call(call, events) {
            Ok(mut empty) => {
                empty.issued = issued;
                Ok(empty)
            }
            Err(error) => Err(error),
        }
    }

    #[cfg(any(test, kani))]
    pub(crate) const fn drained_state(&self) -> Option<(Option<CallHandle>, u16, u64)> {
        let Admission::Ready(events) = self.state else {
            return None;
        };
        let mut index = 0;
        while index < self.sequences.len() {
            if self.sequences[index].is_some() {
                return None;
            }
            index += 1;
        }
        Some((self.call, events, self.issued))
    }
}

impl DtmfToken {
    #[cfg(any(test, kani))]
    pub(crate) const fn parts(self) -> (Option<CallHandle>, u64) {
        (self.call, self.sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::{CallHandle, DtmfDigit, DtmfError, DtmfOutbox, DtmfTiming};

    #[test]
    fn a_drained_outbox_matches_completed_commands() -> Result<(), DtmfError> {
        let timing = DtmfTiming::new(0, 0, 100, 0)?;
        for call in [
            None,
            Some(CallHandle::new(0)),
            Some(CallHandle::new(u64::MAX)),
        ] {
            let mut actual = match call {
                Some(handle) => DtmfOutbox::for_call(handle, 1)?,
                None => DtmfOutbox::new(1)?,
            };
            for completed in 0..=16 {
                let mut restored = DtmfOutbox::after_completions(call, 1, completed)?;
                let expected = Some((call, 1, completed));
                assert_eq!(actual.drained_state(), expected);
                assert_eq!(restored.drained_state(), expected);
                let next = actual.admit(&[DtmfDigit::Zero], timing)?;
                assert_eq!(next.token.parts(), (call, completed + 1));
                assert_eq!(restored.admit(&[DtmfDigit::Zero], timing)?, next);
                assert_eq!(actual.drained_state(), None);
                assert_eq!(restored.drained_state(), None);
                assert!(actual.finish(next.token));
                assert!(restored.finish(next.token));
                assert_eq!(actual.drained_state(), Some((call, 1, completed + 1)));
                assert_eq!(restored.drained_state(), actual.drained_state());
            }
            actual.cancel();
            assert_eq!(actual.drained_state(), None);
        }
        Ok(())
    }
}
