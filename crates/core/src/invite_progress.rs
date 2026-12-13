#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteProgress {
    Calling,
    Proceeding,
    Ringing,
    CancelPending,
    Cancelling { expires: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteInput {
    Provisional(u16),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteAction {
    Wait,
    Ring,
    Cancel,
}

impl InviteProgress {
    pub const fn is_cancelled(self) -> bool {
        matches!(self, Self::CancelPending | Self::Cancelling { .. })
    }

    pub const fn update(self, input: InviteInput, now_ms: u64) -> (Self, InviteAction) {
        use InviteInput::{Cancel, Provisional};
        use InviteProgress::{Calling, CancelPending, Cancelling, Proceeding, Ringing};

        match (self, input) {
            (Calling, Cancel) => (CancelPending, InviteAction::Wait),
            (Proceeding | Ringing, Cancel) | (CancelPending, Provisional(100..=199)) => {
                // RFC 3261 section 9.1 gives the original request 64 times T1 after cancellation.
                let expires = now_ms.saturating_add(64 * 500);
                (Cancelling { expires }, InviteAction::Cancel)
            }
            (Calling | Proceeding, Provisional(180)) => (Ringing, InviteAction::Ring),
            (Calling | Proceeding, Provisional(100..=179 | 181..=199)) => {
                (Proceeding, InviteAction::Wait)
            }
            (Calling | Proceeding | CancelPending, Provisional(0..=99 | 200..=u16::MAX))
            | (Ringing, Provisional(_))
            | (CancelPending, Cancel)
            | (Cancelling { .. }, Cancel | Provisional(_)) => (self, InviteAction::Wait),
        }
    }
}
