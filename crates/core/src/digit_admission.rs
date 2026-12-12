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
