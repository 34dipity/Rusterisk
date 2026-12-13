#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginReservation {
    New,
    Existing,
    Cancelled,
}

pub enum OriginPermit<K, R> {
    Prepared { key: K, request: R },
    Cancelled,
}

impl<K: Eq, R: Eq> OriginPermit<K, R> {
    #[must_use]
    pub fn resolve(
        &self,
        key: &K,
        request: &R,
        reservation: OriginReservation,
    ) -> OriginReservation {
        match self {
            Self::Prepared {
                key: owner,
                request: prepared,
            } if owner == key && prepared == request => reservation,
            Self::Prepared { .. } | Self::Cancelled => OriginReservation::Cancelled,
        }
    }
}

pub enum OriginRecord<R, S> {
    Missing,
    Incoming,
    Deferred(R),
    Started { request: R, result: S },
}

#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum OriginAction<S> {
    Dial,
    Replay(S),
    Conflict,
}

impl<R: Eq, S> OriginRecord<R, S> {
    pub fn decide(self, request: R, reservation: OriginReservation) -> OriginAction<S> {
        if reservation == OriginReservation::Cancelled {
            return OriginAction::Conflict;
        }
        match self {
            Self::Missing if reservation == OriginReservation::New => OriginAction::Dial,
            Self::Deferred(expected) if expected == request => OriginAction::Dial,
            Self::Started {
                request: expected,
                result,
            } if expected == request => OriginAction::Replay(result),
            Self::Missing | Self::Incoming | Self::Deferred(_) | Self::Started { .. } => {
                OriginAction::Conflict
            }
        }
    }
}
