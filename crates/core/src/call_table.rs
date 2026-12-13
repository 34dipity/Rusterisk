#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CallHandle(u64);

impl CallHandle {
    pub const fn new(generation: u64) -> Self {
        Self(generation)
    }

    pub const fn slot(self) -> u8 {
        (self.0.wrapping_sub(1) % 64) as u8
    }

    pub const fn generation(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Vacant(u64),
    Live(CallHandle),
    Ending(CallHandle),
    AwaitingMedia(CallHandle),
}

pub struct CallTable<const N: usize> {
    slots: [Slot; N],
}

impl CallTable<64> {
    #[cfg(any(test, kani))]
    pub(crate) const fn waiting_state(handle: CallHandle) -> Self {
        let mut table = Self::new();
        table.slots[handle.slot() as usize] = Slot::AwaitingMedia(handle);
        table
    }

    #[cfg(any(test, kani))]
    pub(crate) const fn released_state(handle: CallHandle) -> Self {
        let mut table = Self::new();
        table.slots[handle.slot() as usize] = Slot::Vacant(handle.generation());
        table
    }

    #[cfg(any(test, kani))]
    pub(crate) const fn awaits_media(&self, handle: CallHandle) -> bool {
        matches!(self.slots[handle.slot() as usize], Slot::AwaitingMedia(live) if live.0 == handle.0)
    }

    #[cfg(any(test, kani))]
    pub(crate) const fn last_release(&self, probe: CallHandle) -> Option<u64> {
        match self.slots[probe.slot() as usize] {
            Slot::Vacant(last) => Some(last),
            Slot::Live(_) | Slot::Ending(_) | Slot::AwaitingMedia(_) => None,
        }
    }
}

impl<const N: usize> Default for CallTable<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> CallTable<N> {
    pub const fn new() -> Self {
        Self {
            slots: [Slot::Vacant(0); N],
        }
    }

    pub fn available(&self, handle: CallHandle) -> bool {
        let index = usize::from(handle.slot());
        index < N && matches!(self.slots[index], Slot::Vacant(last) if handle.0 > last)
    }

    pub fn admit(&mut self, handle: CallHandle) -> bool {
        if !self.available(handle) {
            return false;
        }
        self.slots[usize::from(handle.slot())] = Slot::Live(handle);
        true
    }

    pub fn teardown(&mut self, handle: CallHandle) -> Option<Teardown> {
        let index = usize::from(handle.slot());
        if index >= N || self.slots[index] != Slot::Live(handle) {
            return None;
        }
        self.slots[index] = Slot::Ending(handle);
        Some(Teardown {
            handle,
            next: Some(TeardownStep::Admissions),
        })
    }

    pub fn await_media(&mut self, teardown: Teardown) -> bool {
        let index = usize::from(teardown.handle.slot());
        if teardown.next.is_some()
            || index >= N
            || self.slots[index] != Slot::Ending(teardown.handle)
        {
            return false;
        }
        self.slots[index] = Slot::AwaitingMedia(teardown.handle);
        true
    }

    pub fn acknowledge(&mut self, handle: CallHandle) -> bool {
        let index = usize::from(handle.slot());
        if index >= N || self.slots[index] != Slot::AwaitingMedia(handle) {
            return false;
        }
        self.slots[index] = Slot::Vacant(handle.0);
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeardownStep {
    Admissions,
    Participants,
    Recordings,
    Dial,
    Media,
}

pub struct Teardown {
    handle: CallHandle,
    next: Option<TeardownStep>,
}

impl Iterator for Teardown {
    type Item = TeardownStep;

    fn next(&mut self) -> Option<TeardownStep> {
        let step = self.next?;
        self.next = match step {
            TeardownStep::Admissions => Some(TeardownStep::Participants),
            TeardownStep::Participants => Some(TeardownStep::Recordings),
            TeardownStep::Recordings => Some(TeardownStep::Dial),
            TeardownStep::Dial => Some(TeardownStep::Media),
            TeardownStep::Media => None,
        };
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::{CallHandle, CallTable};

    #[test]
    fn every_proof_slot_matches_the_reachable_wait_and_release() -> Result<(), &'static str> {
        for generation in (1..=64).chain(u64::MAX - 63..=u64::MAX) {
            let current = CallHandle::new(generation);
            let mut table = CallTable::<64>::new();
            assert!(table.admit(current));
            let mut teardown = table.teardown(current).ok_or("Missing teardown")?;
            for _step in teardown.by_ref() {}
            assert!(table.await_media(teardown));
            assert_eq!(table.slots, CallTable::waiting_state(current).slots);
            assert!(table.awaits_media(current));
            assert!(!table.awaits_media(CallHandle::new(generation ^ 64)));
            for slot in 1..=64 {
                let probe = CallHandle::new(slot);
                assert_eq!(
                    table.last_release(probe),
                    (probe.slot() != current.slot()).then_some(0)
                );
            }
            assert!(table.acknowledge(current));
            assert_eq!(table.slots, CallTable::released_state(current).slots);
            assert!(!table.awaits_media(current));
            for slot in 1..=64 {
                let probe = CallHandle::new(slot);
                let last = if probe.slot() == current.slot() {
                    generation
                } else {
                    0
                };
                assert_eq!(table.last_release(probe), Some(last));
            }
        }
        Ok(())
    }
}
