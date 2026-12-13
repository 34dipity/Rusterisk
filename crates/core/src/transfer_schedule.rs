use crate::{TransferReport, Wake};

const RINGING_INTERVAL_MS: u64 = 1000;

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
