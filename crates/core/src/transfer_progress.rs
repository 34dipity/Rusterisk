#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum TransferSubscription {
    Notify,
    Suppressed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum TransferProgress<F> {
    Rejected(F),
    Trying,
    HandedOff,
    Ringing,
    Answered,
    Failed(F),
}

#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferReply<F> {
    Wait,
    Refuse(F),
    Accept,
    Subscribe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum TransferTracking {
    UntilAnswer,
    UntilHandoff,
}

#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum TransferReport<F> {
    Unchanged,
    Ringing,
    Succeeded,
    Failed(F),
}

impl<F> TransferProgress<F> {
    pub fn report(self, tracking: TransferTracking) -> TransferReport<F> {
        match self {
            Self::Trying => TransferReport::Unchanged,
            Self::HandedOff => match tracking {
                TransferTracking::UntilAnswer => TransferReport::Unchanged,
                TransferTracking::UntilHandoff => TransferReport::Succeeded,
            },
            Self::Ringing => TransferReport::Ringing,
            Self::Answered => TransferReport::Succeeded,
            Self::Failed(failure) | Self::Rejected(failure) => TransferReport::Failed(failure),
        }
    }

    pub fn reply(self, subscription: TransferSubscription) -> TransferReply<F> {
        use TransferSubscription::{Notify, Suppressed};
        match (subscription, self) {
            (_, Self::Rejected(failure)) | (Suppressed, Self::Failed(failure)) => {
                TransferReply::Refuse(failure)
            }
            (Suppressed, Self::Trying) => TransferReply::Wait,
            (Suppressed, Self::HandedOff | Self::Ringing | Self::Answered) => TransferReply::Accept,
            (
                Notify,
                Self::Trying | Self::HandedOff | Self::Ringing | Self::Answered | Self::Failed(_),
            ) => TransferReply::Subscribe,
        }
    }
}
