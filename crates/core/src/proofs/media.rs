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
    let queue = MediaTasks::open_with_slots(owner, kani::any(), slots);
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
        queue.issued() == 9
            && slots.map(|slot| slot.map(|(sequence, _, _)| sequence))
                == [
                    Some(9),
                    Some(2),
                    Some(3),
                    Some(4),
                    Some(5),
                    Some(6),
                    Some(7),
                    Some(8)
                ]
            && waiting == 8
            && selected == Some(2)
    );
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

#[kani::proof]
#[kani::unwind(10)]
fn a_media_reservation_requires_space_and_a_fresh_sequence() {
    use MediaTaskError::{Capacity, Recording as Duplicate};
    use MediaTaskKind::{Playback, Recording};
    use MediaTaskState::Queued;

    let owner = kani::any();
    let issued = kani::any();
    let kind = kani::any();
    let slots: [Option<(u64, MediaTaskKind, MediaTaskState)>; 8] = kani::any();
    let mut recording = false;
    let mut first_free = slots.len();
    for (index, slot) in slots.iter().enumerate() {
        match *slot {
            None => first_free = first_free.min(index),
            Some((sequence, occupied, _)) => {
                if sequence == 0 || sequence > issued {
                    return;
                }
                recording |= occupied == Recording;
            }
        }
    }
    let mut tasks = MediaTasks::open_with_slots(owner, issued, slots);
    let probe = usize::from(kani::any::<u8>() % 8);
    let before = tasks.task_at(probe);
    let result = tasks.reserve(kind);
    assert!(tasks.open_generation() == Some(owner));
    let fresh = u64::try_from(u128::from(issued) + 1);
    let expected = match fresh {
        _ if recording && kind == Recording => Err(Duplicate),
        Ok(sequence) if first_free < slots.len() => {
            Ok(MediaTaskToken::for_sequence(owner, sequence))
        }
        Ok(_) | Err(_) => Err(Capacity),
    };
    assert!(result == expected);
    let after = tasks.task_at(probe);
    match expected {
        Ok(token) => {
            assert!(u128::from(tasks.issued()) == u128::from(issued) + 1);
            assert!(tasks.state(token) == Some(Queued));
            if probe == first_free {
                assert!(after == Some((token, kind, Queued)));
            } else {
                assert!(after == before);
            }
        }
        Err(_) => {
            assert!(tasks.issued() == issued);
            assert!(after == before);
        }
    }

    kani::cover!(issued == 0 && kind == Recording && result.is_ok());
    kani::cover!(issued == u64::MAX - 1 && tasks.issued() == u64::MAX && result.is_ok());
    kani::cover!(issued == u64::MAX && first_free == 0 && result == Err(Capacity));
    kani::cover!(first_free == 8 && issued == 8 && result == Err(Capacity));
    kani::cover!(first_free == 7 && probe == 7 && kind == Playback && result.is_ok());
    kani::cover!(first_free == 0 && recording && kind == Playback && result.is_ok());
    kani::cover!(first_free == 8 && result == Err(Duplicate));
    kani::cover!(first_free < 8 && issued < u64::MAX && result == Err(Duplicate));
}

#[kani::proof]
#[kani::unwind(10)]
fn a_media_start_changes_only_the_eligible_task() {
    use MediaTaskError::{Order, State, Unknown};
    use MediaTaskKind::{Playback, Recording};
    use MediaTaskState::{Active, Paused, Queued};

    let owner = kani::any();
    let requested = kani::any();
    let sequence = kani::any();
    let token = MediaTaskToken::for_sequence(requested, sequence);
    let slots: [Option<(u64, MediaTaskKind, MediaTaskState)>; 8] = kani::any();
    let mut found = None;
    let mut playing = false;
    let mut paused = false;
    let mut earlier = false;
    for (index, slot) in slots.iter().enumerate() {
        let Some((number, kind, state)) = *slot else {
            continue;
        };
        if owner == requested && number == sequence && found.is_none() {
            found = Some((index, kind, state));
        }
        if kind == Playback {
            match state {
                Active => playing = true,
                Paused => paused = true,
                Queued => earlier |= number < sequence,
            }
        }
    }
    let issued = kani::any();
    let mut tasks = MediaTasks::open_with_slots(owner, issued, slots);
    let probe = usize::from(kani::any::<u8>() % 8);
    let before = tasks.task_at(probe);
    assert!(tasks.state(token) == found.map(|(_, _, state)| state));
    let result = tasks.start(token);
    assert!(tasks.open_generation() == Some(owner));
    let expected = match found {
        None => Err(Unknown),
        Some((_, _, Paused)) => Err(State),
        Some((_, Playback, Queued)) if playing || paused || earlier => Err(Order),
        Some((_, _, Active | Queued)) => Ok(()),
    };
    assert!(result == expected);
    assert!(tasks.issued() == issued);
    match found {
        Some((index, kind, _)) if probe == index && expected.is_ok() => {
            assert!(tasks.task_at(probe) == Some((token, kind, Active)));
        }
        Some(_) | None => assert!(tasks.task_at(probe) == before),
    }

    kani::cover!(
        owner != requested
            && slots[7] == Some((sequence, Playback, Queued))
            && result == Err(Unknown)
    );
    kani::cover!(owner == requested && sequence > 0 && result == Err(Unknown));
    kani::cover!(found == Some((7, Playback, Queued)) && probe == 7 && result.is_ok());
    kani::cover!(result == Err(Order) && earlier && !playing && !paused);
    kani::cover!(result == Err(Order) && !earlier && playing && !paused);
    kani::cover!(result == Err(Order) && !earlier && !playing && paused);
    kani::cover!(found == Some((0, Recording, Queued)) && playing && result.is_ok());
    kani::cover!(found == Some((0, Playback, Active)) && result.is_ok());
    kani::cover!(found == Some((0, Playback, Paused)) && result == Err(State));
    kani::cover!(found == Some((0, Recording, Paused)) && result == Err(State));
}

#[kani::proof]
#[kani::unwind(10)]
fn only_a_started_task_can_be_paused_or_resumed() {
    use MediaTaskError::{State, Unknown};
    use MediaTaskKind::{Playback, Recording};
    use MediaTaskState::{Active, Paused, Queued};

    let owner = kani::any();
    let issued = kani::any();
    let requested = kani::any();
    let sequence = kani::any();
    let token = MediaTaskToken::for_sequence(requested, sequence);
    let slots: [Option<(u64, MediaTaskKind, MediaTaskState)>; 8] = kani::any();
    let found = slots
        .iter()
        .enumerate()
        .find_map(|(index, slot)| match slot {
            Some((number, kind, state)) if requested == owner && sequence == *number => {
                Some((index, *kind, *state))
            }
            Some(_) | None => None,
        });
    let probe = usize::from(kani::any::<u8>() % 8);
    let mut tasks = MediaTasks::open_with_slots(owner, issued, slots);
    let before = tasks.task_at(probe);
    let pause: bool = kani::any();
    let result = if pause {
        tasks.pause(token)
    } else {
        tasks.resume(token)
    };
    assert!(tasks.open_generation() == Some(owner));
    let next = if pause { Paused } else { Active };
    let expected = match found {
        None => Err(Unknown),
        Some((_, _, Queued)) => Err(State),
        Some((_, _, Active | Paused)) => Ok(()),
    };
    assert!(result == expected);
    assert!(tasks.issued() == issued);
    match found {
        Some((index, kind, _)) if probe == index && expected.is_ok() => {
            assert!(tasks.task_at(probe) == Some((token, kind, next)));
        }
        Some(_) | None => assert!(tasks.task_at(probe) == before),
    }

    kani::cover!(
        pause
            && result == Err(Unknown)
            && requested != owner
            && slots[0] == Some((sequence, Recording, Active))
    );
    kani::cover!(!pause && result == Err(Unknown) && requested == owner && sequence < issued);
    kani::cover!(pause && result == Err(State));
    kani::cover!(!pause && result == Err(State));
    kani::cover!(pause && found == Some((0, Playback, Active)) && probe == 0);
    kani::cover!(!pause && found == Some((7, Playback, Paused)) && probe == 7);
    kani::cover!(pause && found == Some((7, Recording, Active)) && probe == 7);
    kani::cover!(!pause && found == Some((0, Recording, Paused)) && probe == 0);
    kani::cover!(pause && found == Some((0, Playback, Paused)) && result.is_ok());
    kani::cover!(!pause && found == Some((7, Recording, Active)) && result.is_ok());
}

#[kani::proof]
#[kani::unwind(12)]
fn completion_and_cancellation_release_each_media_slot_once() {
    use MediaTaskError::Ended;
    use MediaTaskKind::{Playback, Recording};
    use MediaTaskState::{Active, Paused, Queued};

    let owner = kani::any();
    let issued = kani::any();
    let requested = kani::any();
    let sequence = kani::any();
    let token = MediaTaskToken::for_sequence(requested, sequence);
    let slots: [Option<(u64, MediaTaskKind, MediaTaskState)>; 8] = kani::any();
    let mut found = None;
    let mut occupied = 0;
    for (index, slot) in slots.iter().enumerate() {
        if let Some((number, _, _)) = *slot {
            occupied += 1;
            if owner == requested && sequence == number {
                if found.is_some() {
                    return;
                }
                found = Some(index);
            }
        }
    }

    let mut tasks = MediaTasks::open_with_slots(owner, issued, slots);
    let probe = usize::from(kani::any::<u8>() % 8);
    let before = tasks.task_at(probe);
    let remaining = if found == Some(probe) { None } else { before };
    let finished = tasks.finish(token);
    assert!(finished == found.is_some());
    assert!(tasks.open_generation() == Some(owner));
    assert!(tasks.issued() == issued);
    assert!(tasks.task_at(probe) == remaining);
    assert!(!tasks.finish(token));
    assert!(tasks.open_generation() == Some(owner));
    assert!(tasks.task_at(probe) == remaining);
    assert!(tasks.issued() == issued);
    let released = tasks.cancel();
    assert!(tasks.open_generation().is_none());
    assert!(released[probe] == remaining.map(|(id, _, _)| id));
    assert!(tasks.task_at(probe).is_none());
    assert!(tasks.next_playback().is_none());
    assert!(tasks.cancel() == [None; 8]);
    assert!(tasks.start(token) == Err(Ended));
    assert!(tasks.pause(token) == Err(Ended));
    assert!(tasks.resume(token) == Err(Ended));
    assert!(tasks.reserve(kani::any()) == Err(Ended));
    assert!(!tasks.finish(token));
    assert!(tasks.issued() == issued);
    assert!(tasks.open_generation().is_none());

    kani::cover!(occupied == 0 && !finished);
    kani::cover!(
        issued > 16
            && sequence == issued
            && occupied == 1
            && finished
            && slots[0] == Some((sequence, Playback, Active))
    );
    kani::cover!(occupied == 8 && !finished && released[7].is_some());
    kani::cover!(occupied == 8 && found == Some(7) && released[0].is_some());
    kani::cover!(
        requested != owner && slots[probe] == Some((sequence, Playback, Active)) && !finished
    );
    kani::cover!(
        requested == owner
            && sequence == 1
            && slots[0] == Some((2, Recording, Active))
            && !finished
    );
    kani::cover!(found == Some(probe) && slots[probe] == Some((sequence, Playback, Queued)));
    kani::cover!(found == Some(probe) && slots[probe] == Some((sequence, Playback, Paused)));
    kani::cover!(found == Some(probe) && slots[probe] == Some((sequence, Recording, Active)));
}
