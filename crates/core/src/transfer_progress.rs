#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferSubscription {
    Notify,
    Suppressed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

impl<F> TransferProgress<F> {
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
