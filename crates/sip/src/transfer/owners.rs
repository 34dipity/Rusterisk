use super::{dialog::Dialog, ReferKey, ReferSubscription};
use crate::{Disconnection, RequestIdentity, SipEvent};
use rsipstack::sip::Request;
use rusterisk_core::TransferSchedule;
use std::collections::BTreeMap;

pub(crate) const CAPACITY: usize = 64;
pub(crate) const LIFETIME_SECONDS: u32 = 600;
const T1: u64 = 500;
pub(crate) const TRANSACTION: u64 = 64 * T1;
// Reserve one round trip for the final reply before the default Timer F.
pub(crate) const ADMISSION: u64 = TRANSACTION - T1;

pub(crate) enum PendingReply {
    Waiting { received: u64 },
    Trying(Vec<u8>),
}

pub(crate) struct Pending {
    pub dialog: Dialog,
    pub request: Request,
    pub identity: RequestIdentity,
    pub subscription: ReferSubscription,
    pub sequence: u32,
    pub deadline: u64,
    pub reply: PendingReply,
}

impl Pending {
    pub fn wake(&self) -> u64 {
        match self.reply {
            // Timer E reaches T2 after the first three retransmission intervals.
            PendingReply::Waiting { received } => received.saturating_add((1 + 2 + 4) * T1),
            PendingReply::Trying(_) => self.deadline,
        }
    }
}

pub(crate) struct Subscription {
    pub dialog: Dialog,
    pub sequence: u32,
    pub state: State,
}

pub(crate) enum State {
    Active(TransferSchedule),
    Terminal { deadline: u64, sequence: u32 },
}

#[derive(Default)]
pub(crate) struct Owners {
    pub pending: BTreeMap<ReferKey, Pending>,
    pub subscriptions: BTreeMap<ReferKey, Subscription>,
}

impl Owners {
    pub fn len(&self) -> usize {
        self.pending.len() + self.subscriptions.len()
    }

    pub fn wake(&self) -> rusterisk_core::Wake {
        use rusterisk_core::Wake;
        let pending = self.pending.values().fold(Wake::Idle, |wake, owner| {
            wake.earliest(Wake::At(owner.wake()))
        });
        self.subscriptions.values().fold(pending, |wake, owner| {
            wake.earliest(match owner.state {
                State::Terminal { deadline, .. } => Wake::At(deadline),
                State::Active(schedule) => schedule.wake(),
            })
        })
    }

    pub fn holds(&self, id: &str, generation: u64) -> bool {
        self.pending
            .values()
            .any(|owner| owner.dialog.id == id && owner.dialog.generation == generation)
            || self
                .subscriptions
                .values()
                .any(|owner| owner.dialog.id == id && owner.dialog.generation == generation)
    }

    pub fn disconnected(&mut self, closed: Disconnection, events: &mut Vec<SipEvent>) {
        self.pending.retain(|key, owner| {
            if !closed.matches(owner.dialog.route) {
                return true;
            }
            events.push(SipEvent::ReferSubscriptionEnded { refer: *key });
            false
        });
        self.subscriptions.retain(|key, owner| {
            if !closed.matches(owner.dialog.route) {
                return true;
            }
            events.push(SipEvent::ReferSubscriptionEnded { refer: *key });
            false
        });
    }
}
