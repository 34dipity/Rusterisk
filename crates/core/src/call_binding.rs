use crate::CallHandle;

pub struct CallBinding<K> {
    initial: CallHandle,
    current: K,
    media_at_start: bool,
}

impl<K> CallBinding<K> {
    pub const fn new(initial: CallHandle, current: K, media_at_start: bool) -> Self {
        Self {
            initial,
            current,
            media_at_start,
        }
    }

    pub const fn initial(&self) -> CallHandle {
        self.initial
    }

    pub const fn current(&self) -> &K {
        &self.current
    }

    pub const fn media_permitted(&self, phone: bool, current_app: bool) -> bool {
        self.media_at_start && phone && current_app
    }
}

impl<K: Clone + Eq> CallBinding<K> {
    pub fn handoff(&mut self, previous: &K, current: &K) {
        if self.current == *previous {
            self.current.clone_from(current);
        }
    }
}
