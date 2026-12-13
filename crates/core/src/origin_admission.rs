#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginReservation {
    New,
    Existing,
    Cancelled,
}

pub enum OriginPermit<K> {
    Prepared(K),
    Cancelled,
}

impl<K: Eq> OriginPermit<K> {
    #[must_use]
    pub fn resolve(&self, key: &K, reservation: OriginReservation) -> OriginReservation {
        match self {
            Self::Prepared(expected) if expected == key => reservation,
            Self::Prepared(_) | Self::Cancelled => OriginReservation::Cancelled,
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
