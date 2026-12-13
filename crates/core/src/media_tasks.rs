#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MediaTaskToken {
    owner: u64,
    sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum MediaTaskKind {
    Playback,
    Recording,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum MediaTaskState {
    Queued,
    Active,
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaTaskError {
    Capacity,
    Ended,
    Unknown,
    Order,
    State,
    Recording,
}

#[derive(Clone, Copy)]
struct Task {
    token: MediaTaskToken,
    kind: MediaTaskKind,
    state: MediaTaskState,
}

enum Admission {
    Open,
    Ended,
}

pub struct MediaTasks {
    owner: u64,
    sequence: u64,
    admission: Admission,
    tasks: [Option<Task>; 8],
}

impl MediaTaskToken {
    #[cfg(any(test, kani))]
    pub(crate) const fn for_sequence(owner: u64, sequence: u64) -> Self {
        Self { owner, sequence }
    }
}

impl MediaTasks {
    #[cfg(any(test, kani))]
    pub(crate) const fn open_with_slots(
        owner: u64,
        issued: u64,
        slots: [Option<(u64, MediaTaskKind, MediaTaskState)>; 8],
    ) -> Self {
        let mut queue = Self::new(owner);
        queue.sequence = issued;
        let mut index = 0;
        while index < slots.len() {
            if let Some((sequence, kind, state)) = slots[index] {
                queue.tasks[index] = Some(Task {
                    token: MediaTaskToken::for_sequence(owner, sequence),
                    kind,
                    state,
                });
            }
            index += 1;
        }
        queue
    }

    #[cfg(any(test, kani))]
    pub(crate) const fn open_generation(&self) -> Option<u64> {
        match self.admission {
            Admission::Open => Some(self.owner),
            Admission::Ended => None,
        }
    }

    #[cfg(any(test, kani))]
    pub(crate) const fn issued(&self) -> u64 {
        self.sequence
    }

    #[cfg(any(test, kani))]
    pub(crate) const fn task_at(
        &self,
        index: usize,
    ) -> Option<(MediaTaskToken, MediaTaskKind, MediaTaskState)> {
        if index >= self.tasks.len() {
            return None;
        }
        match self.tasks[index] {
            Some(task) => Some((task.token, task.kind, task.state)),
            None => None,
        }
    }
}

impl MediaTasks {
    pub const fn new(owner: u64) -> Self {
        Self {
            owner,
            sequence: 0,
            admission: Admission::Open,
            tasks: [None; 8],
        }
    }

    pub fn reserve(&mut self, kind: MediaTaskKind) -> Result<MediaTaskToken, MediaTaskError> {
        if matches!(self.admission, Admission::Ended) {
            return Err(MediaTaskError::Ended);
        }
        if kind == MediaTaskKind::Recording {
            for slot in &self.tasks {
                if matches!(slot, Some(task) if task.kind == kind) {
                    return Err(MediaTaskError::Recording);
                }
            }
        }
        let mut available = None;
        for (index, slot) in self.tasks.iter().enumerate() {
            if slot.is_none() {
                available = Some(index);
                break;
            }
        }
        let index = available.ok_or(MediaTaskError::Capacity)?;
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or(MediaTaskError::Capacity)?;
        let token = MediaTaskToken {
            owner: self.owner,
            sequence,
        };
        self.tasks[index] = Some(Task {
            token,
            kind,
            state: MediaTaskState::Queued,
        });
        self.sequence = sequence;
        Ok(token)
    }

    pub fn state(&self, token: MediaTaskToken) -> Option<MediaTaskState> {
        for slot in &self.tasks {
            match slot {
                Some(task) if task.token == token => return Some(task.state),
                Some(_) | None => {}
            }
        }
        None
    }

    pub fn next_playback(&self) -> Option<MediaTaskToken> {
        let mut next = None;
        for slot in &self.tasks {
            let task = match slot {
                Some(task) if task.kind == MediaTaskKind::Playback => task,
                Some(_) | None => continue,
            };
            match task.state {
                MediaTaskState::Active | MediaTaskState::Paused => return None,
                MediaTaskState::Queued => {
                    next = Some(next.map_or(task.token, |token| task.token.min(token)));
                }
            }
        }
        next
    }

    fn index(&self, token: MediaTaskToken) -> Result<usize, MediaTaskError> {
        if matches!(self.admission, Admission::Ended) {
            return Err(MediaTaskError::Ended);
        }
        for (index, slot) in self.tasks.iter().enumerate() {
            if matches!(slot, Some(task) if task.token == token) {
                return Ok(index);
            }
        }
        Err(MediaTaskError::Unknown)
    }

    pub fn start(&mut self, token: MediaTaskToken) -> Result<(), MediaTaskError> {
        let index = self.index(token)?;
        let task = self.tasks[index].as_ref().ok_or(MediaTaskError::Unknown)?;
        if task.state == MediaTaskState::Queued
            && task.kind == MediaTaskKind::Playback
            && self.next_playback() != Some(token)
        {
            return Err(MediaTaskError::Order);
        }
        let task = self.tasks[index].as_mut().ok_or(MediaTaskError::Unknown)?;
        match task.state {
            MediaTaskState::Queued => {
                task.state = MediaTaskState::Active;
                Ok(())
            }
            MediaTaskState::Active => Ok(()),
            MediaTaskState::Paused => Err(MediaTaskError::State),
        }
    }

    pub fn pause(&mut self, token: MediaTaskToken) -> Result<(), MediaTaskError> {
        let index = self.index(token)?;
        let task = self.tasks[index].as_mut().ok_or(MediaTaskError::Unknown)?;
        match task.state {
            MediaTaskState::Queued => Err(MediaTaskError::State),
            MediaTaskState::Active | MediaTaskState::Paused => {
                task.state = MediaTaskState::Paused;
                Ok(())
            }
        }
    }

    pub fn resume(&mut self, token: MediaTaskToken) -> Result<(), MediaTaskError> {
        let index = self.index(token)?;
        let task = self.tasks[index].as_mut().ok_or(MediaTaskError::Unknown)?;
        match task.state {
            MediaTaskState::Queued => Err(MediaTaskError::State),
            MediaTaskState::Active | MediaTaskState::Paused => {
                task.state = MediaTaskState::Active;
                Ok(())
            }
        }
    }

    pub fn finish(&mut self, token: MediaTaskToken) -> bool {
        for slot in &mut self.tasks {
            if matches!(slot, Some(task) if task.token == token) {
                *slot = None;
                return true;
            }
        }
        false
    }

    pub fn cancel(&mut self) -> [Option<MediaTaskToken>; 8] {
        self.admission = Admission::Ended;
        self.tasks
            .each_mut()
            .map(|slot| slot.take().map(|task| task.token))
    }
}

#[cfg(test)]
mod tests {
    use super::{MediaTaskError, MediaTaskKind, MediaTaskState, MediaTaskToken, MediaTasks};

    #[test]
    fn a_queue_with_reused_slots_matches_the_production_schedule() -> Result<(), MediaTaskError> {
        use MediaTaskKind::{Playback, Recording};
        use MediaTaskState::{Active, Paused, Queued};

        let mut live = MediaTasks::new(37);
        let first = live.reserve(Playback)?;
        let second = live.reserve(Playback)?;
        let recording = live.reserve(Recording)?;
        let third = live.reserve(Playback)?;
        live.start(first)?;
        live.start(recording)?;
        assert!(live.finish(first));
        live.start(second)?;
        live.pause(second)?;
        let last = live.reserve(Playback)?;

        let mut rebuilt = MediaTasks::open_with_slots(
            37,
            5,
            [
                Some((5, Playback, Queued)),
                Some((2, Playback, Paused)),
                Some((3, Recording, Active)),
                Some((4, Playback, Queued)),
                None,
                None,
                None,
                None,
            ],
        );
        for (index, token) in [first, second, recording, third, last]
            .into_iter()
            .enumerate()
        {
            assert_eq!(MediaTaskToken::for_sequence(37, index as u64 + 1), token);
            assert_eq!(rebuilt.state(token), live.state(token));
        }
        for queue in [&mut live, &mut rebuilt] {
            assert_eq!(queue.next_playback(), None);
            assert_eq!(queue.start(last), Err(MediaTaskError::Order));
            queue.resume(second)?;
            assert!(queue.finish(second));
            assert_eq!(queue.next_playback(), Some(third));
            assert_eq!(queue.reserve(Recording), Err(MediaTaskError::Recording));
            assert_eq!(
                queue.reserve(Playback)?,
                MediaTaskToken::for_sequence(37, 6)
            );
        }
        Ok(())
    }

    #[test]
    fn the_queue_probe_reports_each_live_slot_after_reuse() -> Result<(), MediaTaskError> {
        use MediaTaskKind::{Playback, Recording};
        use MediaTaskState::{Active, Paused, Queued};

        let mut tasks = MediaTasks::new(27);
        let first = tasks.reserve(Playback)?;
        let recording = tasks.reserve(Recording)?;
        tasks.start(first)?;
        tasks.start(recording)?;
        tasks.pause(recording)?;
        let second = tasks.reserve(Playback)?;
        assert!(tasks.finish(first));
        let third = tasks.reserve(Playback)?;
        tasks.start(second)?;
        assert_eq!(tasks.issued(), 4);
        assert_eq!(tasks.open_generation(), Some(27));
        assert_eq!(tasks.task_at(0), Some((third, Playback, Queued)));
        assert_eq!(tasks.task_at(1), Some((recording, Recording, Paused)));
        assert_eq!(tasks.task_at(2), Some((second, Playback, Active)));
        for index in 3..8 {
            assert_eq!(tasks.task_at(index), None);
        }
        tasks.cancel();
        assert_eq!(tasks.issued(), 4);
        assert_eq!(tasks.open_generation(), None);
        for index in 0..8 {
            assert_eq!(tasks.task_at(index), None);
        }
        Ok(())
    }
}
