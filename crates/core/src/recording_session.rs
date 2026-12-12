use crate::CallHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingEnd {
    Finish,
    Cancel,
}

#[derive(Clone, Copy)]
enum Phase {
    Pending,
    Active,
    Ending(RecordingEnd),
}

pub struct RecordingSession {
    recipient: CallHandle,
    phase: Phase,
}

impl RecordingSession {
    pub const fn new(recipient: CallHandle) -> Self {
        Self {
            recipient,
            phase: Phase::Pending,
        }
    }

    pub const fn pending(&self) -> bool {
        matches!(self.phase, Phase::Pending)
    }

    pub const fn ending(&self) -> bool {
        matches!(self.phase, Phase::Ending(_))
    }

    pub fn admit(&mut self) {
        if self.pending() {
            self.phase = Phase::Active;
        }
    }

    #[must_use]
    pub fn end(&mut self, mode: RecordingEnd) -> bool {
        match (self.phase, mode) {
            (Phase::Ending(_), _) | (Phase::Pending, RecordingEnd::Finish) => false,
            (Phase::Pending, RecordingEnd::Cancel) | (Phase::Active, _) => {
                self.phase = Phase::Ending(mode);
                true
            }
        }
    }

    pub fn finish(self) -> Option<CallHandle> {
        match self.phase {
            Phase::Active | Phase::Ending(RecordingEnd::Finish) => Some(self.recipient),
            Phase::Pending | Phase::Ending(RecordingEnd::Cancel) => None,
        }
    }
}
