use crate::CallHandle;

pub struct RecordingSession {
    recipient: CallHandle,
    admitted: bool,
}

impl RecordingSession {
    pub const fn new(recipient: CallHandle) -> Self {
        Self {
            recipient,
            admitted: false,
        }
    }

    pub const fn pending(&self) -> bool {
        !self.admitted
    }

    pub const fn ending(&self) -> bool {
        false
    }

    pub fn admit(&mut self) {
        self.admitted = true;
    }

    pub fn finish(self) -> Option<CallHandle> {
        self.admitted.then_some(self.recipient)
    }
}
