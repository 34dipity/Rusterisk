use crate::{TransferReport, Wake};

const RINGING_INTERVAL_MS: u64 = 1000;
const T1_MS: u64 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferAdmission {
    received: u64,
    trying: u64,
    deadline: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdmissionStatus {
    Waiting,
    Trying { delay_ms: u64 },
    Expired,
}

impl TransferAdmission {
    pub const TRANSACTION_MS: u64 = 64 * T1_MS;

    pub fn start(received: u64) -> Option<Self> {
        // Reserve one round trip for the final reply before the default Timer F.
        let deadline = received.checked_add(Self::TRANSACTION_MS - T1_MS)?;
        // RFC 4320 section 4.1 uses the first reset of Timer E to T2.
        let trying = received + (1 + 2 + 4) * T1_MS;
        Some(Self {
            received,
            trying,
            deadline,
        })
    }

    pub const fn wake(self, sent_trying: bool) -> u64 {
        if sent_trying {
            self.deadline
        } else {
            self.trying
        }
    }

    pub const fn status(self, now_ms: u64) -> AdmissionStatus {
        if now_ms < self.trying {
            AdmissionStatus::Waiting
        } else if now_ms < self.deadline {
            AdmissionStatus::Trying {
                delay_ms: now_ms - self.received,
            }
        } else {
            AdmissionStatus::Expired
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferProvisional {
    Trying,
    Ringing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ringing {
    Unseen { earliest: u64 },
    Queued { earliest: u64 },
    Reported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferSchedule {
    expires: u64,
    ringing: Ringing,
}

#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferNotice<F> {
    Wait(TransferSchedule),
    Ringing {
        next: TransferSchedule,
        remaining_ms: u64,
    },
    Succeeded,
    Failed(F),
    Expired(TransferProvisional),
}

impl TransferSchedule {
    pub fn start(now_ms: u64, seconds: u32) -> Option<Self> {
        if seconds == 0 {
            return None;
        }
        let expires = now_ms.checked_add(u64::from(seconds) * 1000)?;
        Some(Self {
            expires,
            ringing: Ringing::Unseen {
                earliest: now_ms.checked_add(RINGING_INTERVAL_MS)?,
            },
        })
    }

    pub const fn live(self, now_ms: u64) -> bool {
        now_ms < self.expires
    }

    pub fn refresh(self, now_ms: u64, seconds: u32) -> Option<Self> {
        if !self.live(now_ms) {
            return None;
        }
        let mut next = Self::start(now_ms, seconds)?;
        if self.current() == TransferProvisional::Ringing {
            next.ringing = Ringing::Reported;
        }
        Some(next)
    }

    pub const fn current(self) -> TransferProvisional {
        match self.ringing {
            Ringing::Unseen { .. } => TransferProvisional::Trying,
            Ringing::Queued { .. } | Ringing::Reported => TransferProvisional::Ringing,
        }
    }

    pub const fn wake(self) -> Wake {
        match self.ringing {
            Ringing::Queued { earliest } => Wake::At(self.expires).earliest(Wake::At(earliest)),
            Ringing::Unseen { .. } | Ringing::Reported => Wake::At(self.expires),
        }
    }

    pub fn advance<F>(mut self, now_ms: u64, report: TransferReport<F>) -> TransferNotice<F> {
        if !self.live(now_ms) {
            return TransferNotice::Expired(self.current());
        }
        match report {
            TransferReport::Succeeded => return TransferNotice::Succeeded,
            TransferReport::Failed(failure) => return TransferNotice::Failed(failure),
            TransferReport::Unchanged => {}
            TransferReport::Ringing => {
                if let Ringing::Unseen { earliest } = self.ringing {
                    self.ringing = Ringing::Queued { earliest };
                }
            }
        }
        if let Ringing::Queued { earliest } = self.ringing {
            if now_ms >= earliest {
                self.ringing = Ringing::Reported;
                return TransferNotice::Ringing {
                    next: self,
                    remaining_ms: self.expires - now_ms,
                };
            }
        }
        TransferNotice::Wait(self)
    }
}
