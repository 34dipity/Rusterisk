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
