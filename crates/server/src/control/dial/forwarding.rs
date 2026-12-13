use super::{fork_error, CallKey, Control, ControlError, Destination, DialFailure, Outcome, Wake};
use rusterisk_core::{ForwardAction, ForwardWait};

pub(in crate::control) enum PendingDial {
    Pickup(Destination),
    Forward {
        destination: Destination,
        wait: ForwardWait,
    },
}

impl PendingDial {
    pub(in crate::control) fn take_pickup(pending: &mut Option<Self>) -> Option<Destination> {
        match pending.take()? {
            Self::Pickup(destination) => Some(destination),
            forward @ Self::Forward { .. } => {
                *pending = Some(forward);
                None
            }
        }
    }
}

impl Control {
    fn forward_capacity(&self) -> (usize, usize) {
        (self.free_call_slots(), self.channels.awaiting_release())
    }

    pub(super) fn forward_wake(&self, pending: &PendingDial) -> Wake {
        match pending {
            PendingDial::Pickup(_) => Wake::Idle,
            PendingDial::Forward { wait, .. } => {
                let (available, releasing) = self.forward_capacity();
                wait.wake(available, releasing)
            }
        }
    }

    pub(crate) fn forward(
        &mut self,
        parent: &CallKey,
        destination: Destination,
        now: u64,
        timestamp: &str,
        room: usize,
    ) -> Result<Outcome, ControlError> {
        self.forward_since(parent, destination, now, now, timestamp, room)
    }

    pub(crate) fn forward_since(
        &mut self,
        parent: &CallKey,
        destination: Destination,
        since: u64,
        now: u64,
        timestamp: &str,
        room: usize,
    ) -> Result<Outcome, ControlError> {
        let routes = self.phone_routes(parent)?;
        let (required, timeout) = match &destination {
            Destination::Local(number) => {
                let group = routes
                    .ring(number)
                    .ok_or(ControlError::NotFound("Number not found"))?;
                (group.members.len(), group.timeout)
            }
            Destination::Trunk { .. } => {
                let source = self
                    .channels
                    .by_key(parent)
                    .ok_or(ControlError::NotFound("Source not found"))?;
                let phone = routes
                    .ring(&source.endpoint)
                    .ok_or(ControlError::NotFound("Phone not found"))?;
                (1, phone.timeout)
            }
        };
        let wait = ForwardWait::new(required, since, timeout).map_err(fork_error)?;
        self.dispatch_forward(parent, destination, wait, now, timestamp, room)
    }

    fn dispatch_forward(
        &mut self,
        parent: &CallKey,
        destination: Destination,
        wait: ForwardWait,
        now: u64,
        timestamp: &str,
        room: usize,
    ) -> Result<Outcome, ControlError> {
        let (available, releasing) = self.forward_capacity();
        match wait.decide(now, available, releasing, room) {
            ForwardAction::Wait(wait) => {
                self.channels.require_key_mut(parent)?.pending_dial =
                    Some(PendingDial::Forward { destination, wait });
                return Ok(Outcome::empty());
            }
            ForwardAction::Ring { since } => {
                match self.ring_number(parent, destination, since, timestamp) {
                    Err(ControlError::Capacity) => {}
                    result => return result,
                }
            }
            ForwardAction::Congestion => {
                self.call_capacity_refusals = self.call_capacity_refusals.saturating_add(1);
            }
        }
        self.finish_failed_number(parent, DialFailure::Congestion, now, timestamp)
    }

    pub(super) fn resume_forwards(
        &mut self,
        now: u64,
        timestamp: &str,
        room: usize,
    ) -> Result<Outcome, ControlError> {
        let ready = self
            .channels
            .by_slot()
            .filter_map(|entry| {
                let pending = entry.pending_dial.as_ref()?;
                match self.forward_wake(pending) {
                    Wake::At(deadline) if now < deadline => None,
                    Wake::Idle => None,
                    Wake::Now | Wake::At(_) => Some(CallKey {
                        id: entry.snapshot.id.clone(),
                        generation: entry.call.generation(),
                    }),
                }
            })
            .collect::<Vec<_>>();
        let mut outcome = Outcome::empty();
        for parent in ready {
            let Some(entry) = self.channels.by_key_mut(&parent) else {
                continue;
            };
            let Some(PendingDial::Forward { destination, wait }) = entry.pending_dial.take() else {
                return Err(ControlError::Conflict("Pending forward changed"));
            };
            let left = room.saturating_sub(outcome.effects.len());
            outcome.append(self.dispatch_forward(
                &parent,
                destination,
                wait,
                now,
                timestamp,
                left,
            )?);
        }
        Ok(outcome)
    }
}
