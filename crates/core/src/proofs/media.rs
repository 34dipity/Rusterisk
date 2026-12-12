use crate::{MediaTaskError, MediaTaskKind, MediaTaskState, MediaTaskToken, MediaTasks};

fn playback_order(owner: u64, pause: bool, resume: bool) -> Result<(), MediaTaskError> {
    let mut tasks = MediaTasks::new(owner);
    let playing = tasks.reserve(MediaTaskKind::Playback)?;
    let waiting = tasks.reserve(MediaTaskKind::Playback)?;
    assert!(tasks.next_playback() == Some(playing));
    assert!(tasks.start(waiting) == Err(MediaTaskError::Order));
    tasks.start(playing)?;
    if pause {
        tasks.pause(playing)?;
        assert!(tasks.start(playing) == Err(MediaTaskError::State));
        assert!(tasks.state(playing) == Some(MediaTaskState::Paused));
    }
    if resume {
        tasks.resume(playing)?;
        assert!(tasks.state(playing) == Some(MediaTaskState::Active));
    }
    assert!(tasks.next_playback().is_none());
    assert!(tasks.start(waiting) == Err(MediaTaskError::Order));
    assert!(tasks.finish(playing));
    let last = tasks.reserve(MediaTaskKind::Playback)?;
    assert!(playing < waiting && waiting < last);
    assert!(!tasks.finish(playing));
    assert!(tasks.next_playback() == Some(waiting));
    assert!(tasks.start(last) == Err(MediaTaskError::Order));
    tasks.start(waiting)?;
    assert!(tasks.finish(waiting));
    assert!(tasks.next_playback() == Some(last));
    Ok(())
}

#[kani::proof]
#[kani::unwind(10)]
fn slot_reuse_cannot_move_new_playback_ahead_of_the_queue() {
    let pause: bool = kani::any();
    let resume: bool = kani::any();
    let result = playback_order(kani::any(), pause, resume);
    assert!(result.is_ok());
    kani::cover!(result.is_ok() && pause && !resume);
    kani::cover!(result.is_ok() && pause && resume);
    kani::cover!(result.is_ok() && !pause);
}

fn recording_lifetime(owner: u64, start: bool, pause: bool) -> Result<(), MediaTaskError> {
    use MediaTaskKind::{Playback, Recording};
    use MediaTaskState::{Active, Paused, Queued};
    let mut tasks = MediaTasks::new(owner);
    let playing = tasks.reserve(Playback)?;
    tasks.start(playing)?;
    let task = tasks.reserve(Recording)?;
    assert!(tasks.reserve(Recording) == Err(MediaTaskError::Recording));
    if start {
        tasks.start(task)?;
        if pause {
            tasks.pause(task)?;
        }
    } else {
        assert!(tasks.pause(task) == Err(MediaTaskError::State));
        assert!(tasks.resume(task) == Err(MediaTaskError::State));
    }
    let expected = match (start, pause) {
        (false, _) => Queued,
        (true, false) => Active,
        (true, true) => Paused,
    };
    assert!(tasks.reserve(Recording) == Err(MediaTaskError::Recording));
    assert!(tasks.state(task) == Some(expected));
    assert!(tasks.state(playing) == Some(Active));
    assert!(tasks.finish(task));
    let next = tasks.reserve(Recording)?;
    assert!(next > task && !tasks.finish(task));
    tasks.start(next)?;
    assert!(tasks.state(next) == Some(Active));
    assert!(tasks.state(playing) == Some(Active));
    Ok(())
}

#[kani::proof]
#[kani::unwind(10)]
fn recording_is_exclusive_during_playback_until_it_finishes() {
    let start: bool = kani::any();
    let pause: bool = kani::any();
    let result = recording_lifetime(kani::any(), start, pause);
    assert!(result.is_ok());
    kani::cover!(result.is_ok() && !start);
    kani::cover!(result.is_ok() && start && !pause);
    kani::cover!(result.is_ok() && start && pause);
}

#[kani::proof]
#[kani::unwind(10)]
fn only_the_earliest_playback_is_ready_across_all_eight_slots() {
    use MediaTaskKind::{Playback, Recording};
    use MediaTaskState::{Active, Paused, Queued};

    let slots: [Option<(u64, MediaTaskKind, MediaTaskState)>; 8] = kani::any();
    let owner = kani::any();
    let queue = MediaTasks::open_with_slots(owner, u64::MAX, slots);
    let next = queue.next_playback();
    let mut selected = None;
    let mut waiting = 0;
    let mut playing = false;
    let mut paused = false;
    let mut recording = false;
    for slot in slots {
        match slot {
            None => {}
            Some((_, Recording, _)) => recording = true,
            Some((_, Playback, Active)) => playing = true,
            Some((_, Playback, Paused)) => paused = true,
            Some((sequence, Playback, Queued)) => {
                waiting += 1;
                if next == Some(MediaTaskToken::for_sequence(owner, sequence)) {
                    selected = Some(sequence);
                }
            }
        }
    }
    assert!(next.is_some() == (waiting > 0 && !playing && !paused));
    assert!(selected.is_some() == next.is_some());
    let probe = usize::from(kani::any::<u8>() % 8);
    if let (Some(first), Some((sequence, Playback, Queued))) = (selected, slots[probe]) {
        assert!(first <= sequence);
    }

    kani::cover!(slots == [None; 8] && next.is_none());
    kani::cover!(
        waiting == 8
            && selected == Some(8)
            && slots[7] == Some((8, Playback, Queued))
            && slots[0] == Some((9, Playback, Queued))
    );
    kani::cover!(waiting == 7 && playing && next.is_none());
    kani::cover!(waiting == 7 && paused && next.is_none());
    kani::cover!(recording && !playing && !paused && waiting == 0 && next.is_none());
    kani::cover!(recording && waiting == 7 && next.is_some());
    kani::cover!(waiting == 1 && selected == Some(u64::MAX));
    kani::cover!(
        slots[0] == Some((4, Playback, Queued))
            && slots[1].is_none()
            && slots[2] == Some((3, Playback, Queued))
            && selected == Some(3)
    );
}
