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
    CancellingAdmission,
    Ending(RecordingEnd),
}

/// Completion consumes the session so a duplicate signal has no result to send.
///
/// ```compile_fail,E0382
/// use rusterisk_core::{CallHandle, RecordingSession};
///
/// fn finish_twice(session: RecordingSession) -> [Option<CallHandle>; 2] {
///     [session.finish(), session.finish()]
/// }
/// ```
///
/// A pending recording has no duplicate session.
///
/// ```compile_fail,E0599
/// use rusterisk_core::RecordingSession;
///
/// fn duplicate(session: RecordingSession) -> RecordingSession {
///     session.clone()
/// }
/// ```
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
        matches!(self.phase, Phase::CancellingAdmission | Phase::Ending(_))
    }

    pub const fn accepts_refusal(&self) -> bool {
        matches!(self.phase, Phase::Pending | Phase::CancellingAdmission)
    }

    pub fn admit(&mut self) {
        self.phase = match self.phase {
            Phase::Pending => Phase::Active,
            Phase::CancellingAdmission => Phase::Ending(RecordingEnd::Cancel),
            Phase::Active | Phase::Ending(_) => self.phase,
        };
    }

    #[must_use]
    pub fn end(&mut self, mode: RecordingEnd) -> bool {
        self.phase = match (self.phase, mode) {
            (Phase::Pending, RecordingEnd::Cancel) => Phase::CancellingAdmission,
            (Phase::Active, _) => Phase::Ending(mode),
            (Phase::Ending(_) | Phase::CancellingAdmission, _)
            | (Phase::Pending, RecordingEnd::Finish) => return false,
        };
        true
    }

    pub fn release(&mut self) {
        if matches!(self.phase, Phase::Active) {
            self.phase = Phase::Ending(RecordingEnd::Finish);
        }
    }

    pub fn finish(self) -> Option<CallHandle> {
        match self.phase {
            Phase::Active | Phase::Ending(RecordingEnd::Finish) => Some(self.recipient),
            Phase::Pending | Phase::CancellingAdmission | Phase::Ending(RecordingEnd::Cancel) => {
                None
            }
        }
    }
}
