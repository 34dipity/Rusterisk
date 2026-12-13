use super::{dialog::Dialog, ReferKey, ReferSubscription};
use crate::{Disconnection, RequestIdentity, SipEvent};
use rsipstack::sip::Request;
use rusterisk_core::{TransferAdmission, TransferSchedule};
use std::collections::BTreeMap;

pub(crate) const CAPACITY: usize = 64;
pub(crate) const LIFETIME_SECONDS: u32 = 600;
pub(crate) const TRANSACTION: u64 = TransferAdmission::TRANSACTION_MS;

pub(crate) struct Pending {
    pub dialog: Dialog,
    pub request: Request,
    pub identity: RequestIdentity,
    pub subscription: ReferSubscription,
    pub sequence: u32,
    pub admission: TransferAdmission,
    pub trying: Option<Vec<u8>>,
}

impl Pending {
    pub fn wake(&self) -> u64 {
        self.admission.wake(self.trying.is_some())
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
