use crate::AudioGate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerMediaDirection {
    SendReceive,
    SendOnly,
    ReceiveOnly,
    Inactive,
}

impl PeerMediaDirection {
    pub const fn reciprocal(self) -> Self {
        match self {
            Self::SendReceive => Self::SendReceive,
            Self::SendOnly => Self::ReceiveOnly,
            Self::ReceiveOnly => Self::SendOnly,
            Self::Inactive => Self::Inactive,
        }
    }

    /// Both directions describe the same endpoint.
    pub const fn intersection(self, other: Self) -> Self {
        match (
            self.can_send() && other.can_send(),
            self.can_receive() && other.can_receive(),
        ) {
            (true, true) => Self::SendReceive,
            (true, false) => Self::SendOnly,
            (false, true) => Self::ReceiveOnly,
            (false, false) => Self::Inactive,
        }
    }

    /// A reciprocal answer lets the peer resume after hold.
    /// A stricter local answer keeps its restriction across later offers.
    pub fn peer_limit_after_local_answer(self, answer: Self) -> Option<Self> {
        if !self.allows_answer(answer) {
            return None;
        }
        let peer = answer.reciprocal();
        Some(if peer == self {
            Self::SendReceive
        } else {
            peer
        })
    }

    pub const fn allows_answer(self, answer: Self) -> bool {
        (!answer.can_send() || self.can_receive()) && (!answer.can_receive() || self.can_send())
    }

    pub const fn can_send(self) -> bool {
        match self {
            Self::SendReceive | Self::SendOnly => true,
            Self::ReceiveOnly | Self::Inactive => false,
        }
    }

    pub const fn can_receive(self) -> bool {
        match self {
            Self::SendReceive | Self::ReceiveOnly => true,
            Self::SendOnly | Self::Inactive => false,
        }
    }

    pub(crate) const fn restrict(self, local: AudioGate) -> AudioGate {
        match self {
            Self::SendReceive => local,
            Self::Inactive => AudioGate::Closed,
            Self::SendOnly => match local {
                AudioGate::Open | AudioGate::OutgoingMuted => AudioGate::OutgoingMuted,
                AudioGate::IncomingMuted | AudioGate::Closed => AudioGate::Closed,
            },
            Self::ReceiveOnly => match local {
                AudioGate::Open | AudioGate::IncomingMuted => AudioGate::IncomingMuted,
                AudioGate::OutgoingMuted | AudioGate::Closed => AudioGate::Closed,
            },
        }
    }
}
