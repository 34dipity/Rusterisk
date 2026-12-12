use crate::{MediaTaskError, MediaTaskKind, MediaTaskState, MediaTasks};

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
