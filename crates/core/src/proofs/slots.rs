use crate::{CallHandle, CallTable};

#[kani::proof]
#[kani::unwind(2)]
fn admission_is_exclusive_in_each_of_the_sixty_four_slots() {
    let first: u64 = kani::any();
    let second: u64 = kani::any();
    let current = CallHandle::new(first);
    let other = CallHandle::new(second);
    let mut table = CallTable::<64>::new();
    let collision = first != 0 && first % 64 == second % 64;
    let eligible = second != 0 && !collision;
    assert!(table.available(current) == (first != 0));
    assert!(table.admit(current) == (first != 0));
    assert!(!table.available(current));
    assert!(table.available(other) == eligible);
    assert!(table.admit(other) == eligible);
    assert!(!table.available(current));
    assert!(!table.available(other));
    assert!((current.slot() == other.slot()) == (first % 64 == second % 64));
    kani::cover!(first == 0 && eligible);
    kani::cover!(first == 64 && second == 1 && eligible);
    kani::cover!(first == u64::MAX && collision && first != second);
    kani::cover!(first != 0 && first == second);
}

#[kani::proof]
#[kani::unwind(2)]
fn competing_teardowns_do_not_remove_a_different_generation() {
    let current = CallHandle::new(kani::any());
    let other = CallHandle::new(kani::any());
    let mut table = CallTable::<64>::new();
    let admitted = table.admit(current);
    let joined = table.admit(other);
    assert!(!table.acknowledge(current));
    assert!(table.teardown(current).is_some() == admitted);
    assert!(table.teardown(other).is_some() == joined);
    kani::cover!(admitted && joined);
    kani::cover!(admitted && !joined && other != current && other.slot() == current.slot());
    kani::cover!(!admitted && joined);
    kani::cover!(admitted && other == current);
}

#[kani::proof]
#[kani::unwind(2)]
fn media_acknowledgement_allows_only_a_newer_generation_in_the_same_slot() {
    let generation = kani::any::<u64>().max(1);
    let next = (kani::any::<u64>() & !63) | (generation & 63);
    let current = CallHandle::new(generation);
    let candidate = CallHandle::new(next);
    let mut table = CallTable::released_state(current);
    assert!(candidate.slot() == current.slot());
    assert!(table.available(candidate) == (next > generation));
    let admitted = table.admit(candidate);
    assert!(admitted == (next > generation));
    assert!(!table.acknowledge(current));
    assert!(table.teardown(current).is_none());
    assert!(table.teardown(candidate).is_some() == admitted);
    kani::cover!(next == generation);
    kani::cover!(next < generation && generation == u64::MAX);
    kani::cover!(current.slot() == 63 && admitted);
    kani::cover!(current.slot() == 0 && admitted && next > generation.saturating_add(64));
}

fn submit_teardown(target: &mut CallTable<1>, key: CallHandle) -> bool {
    let mut source = CallTable::<2>::new();
    assert!(source.admit(key));
    let Some(mut receipt) = source.teardown(key) else {
        assert!(false, "admission must yield a teardown");
        return false;
    };
    for _step in receipt.by_ref() {}
    target.await_media(receipt)
}

#[kani::proof]
#[kani::unwind(7)]
fn a_completed_teardown_requires_the_matching_ending_slot() {
    let current = CallHandle::new((kani::any::<u64>() & !63) | 1);
    let outside: bool = kani::any();
    let submitted = CallHandle::new((kani::any::<u64>() & !63) | (1 + u64::from(outside)));
    let mut table = CallTable::<1>::new();
    assert!(!submit_teardown(&mut table, submitted));
    assert!(table.admit(current));
    assert!(!submit_teardown(&mut table, submitted));
    assert!(!table.acknowledge(current));
    let Some(mut cleanup) = table.teardown(current) else {
        assert!(false, "rejected receipts must preserve the live call");
        return;
    };
    for _step in cleanup.by_ref() {}
    let accepted = submit_teardown(&mut table, submitted);
    assert!(accepted == (submitted == current));
    assert!(table.await_media(cleanup) != accepted);
    assert!(!submit_teardown(&mut table, submitted));
    assert!(table.acknowledge(current));
    assert!(!submit_teardown(&mut table, submitted));
    assert!(!table.acknowledge(current));
    assert!(!table.admit(current));
    kani::cover!(accepted);
    kani::cover!(outside && !accepted);
    kani::cover!(!outside && submitted < current);
    kani::cover!(!outside && submitted > current);
}

fn matches_release(table: &CallTable<64>, current: CallHandle, probe: CallHandle) -> bool {
    let last = if probe.slot() == current.slot() {
        current.generation()
    } else {
        0
    };
    table.last_release(probe) == Some(last)
}

#[kani::proof]
#[kani::unwind(2)]
fn acknowledgement_records_the_released_generation_and_preserves_other_slots() {
    let generation = kani::any::<u64>().max(1);
    let current = CallHandle::new(generation);
    let candidate = CallHandle::new((kani::any::<u64>() & !63) | (generation & 63));
    let mut table = CallTable::waiting_state(current);
    assert!(candidate.slot() == current.slot());
    assert!(!table.available(candidate));
    if current != candidate {
        assert!(!table.acknowledge(candidate));
    }
    assert!(table.acknowledge(current));
    let probe = CallHandle::new(kani::any());
    assert!(matches_release(&table, current, probe));
    kani::cover!(current == candidate && probe.slot() == current.slot());
    kani::cover!(candidate < current && probe.slot() != current.slot());
    kani::cover!(candidate > current && current.slot() == 63);
    kani::cover!(generation == u64::MAX && probe == current);
}

#[kani::proof]
#[kani::unwind(7)]
fn completed_cleanup_places_only_the_live_generation_in_media_wait() {
    let generation = kani::any::<u64>().max(1);
    let current = CallHandle::new(generation);
    let mut table = CallTable::<64>::new();
    assert!(table.admit(current));
    let Some(mut teardown) = table.teardown(current) else {
        assert!(false, "live call must own its teardown");
        return;
    };
    for _step in teardown.by_ref() {}
    assert!(table.await_media(teardown));
    let probe = CallHandle::new(kani::any());
    assert!(table.awaits_media(current));
    if probe.slot() != current.slot() {
        assert!(table.last_release(probe) == Some(0));
    }
    kani::cover!(probe.slot() != current.slot());
    kani::cover!(probe == current && current.slot() == 63);
    kani::cover!(generation == u64::MAX && probe == current);
}

#[kani::proof]
#[kani::unwind(2)]
fn released_slots_ignore_duplicate_media_and_teardown_notices() {
    let generation = kani::any::<u64>().max(1);
    let current = CallHandle::new(generation);
    let candidate = CallHandle::new(kani::any());
    let mut table = CallTable::released_state(current);
    assert!(!table.acknowledge(candidate));
    assert!(table.teardown(candidate).is_none());
    let probe = CallHandle::new(kani::any());
    assert!(matches_release(&table, current, probe));
    kani::cover!(current == candidate && current.slot() == probe.slot());
    kani::cover!(current != candidate && current.slot() == candidate.slot());
    kani::cover!(candidate.slot() != current.slot() && probe == candidate);
}

#[kani::proof]
#[kani::unwind(2)]
fn a_media_release_preserves_a_live_call_in_any_other_slot() {
    let retiring = kani::any::<u64>().max(1);
    let candidate: u64 = kani::any();
    let old = CallHandle::new(retiring);
    let other = CallHandle::new(candidate);
    let index = |generation: u64| ((u128::from(generation) + 63) % 64) as u8;
    let separate = index(retiring) != index(candidate);
    let eligible = candidate != 0 && separate;
    let mut table = CallTable::waiting_state(old);
    assert!(old.slot() == index(retiring));
    assert!(other.slot() == index(candidate));
    assert!(table.admit(other) == eligible);
    assert!(table.awaits_media(old));
    if other != old {
        assert!(!table.acknowledge(other));
    }
    assert!(table.acknowledge(old));
    assert!(!table.acknowledge(old));
    assert!(table.last_release(old) == Some(retiring));
    assert!(table.available(other) == (!separate && candidate > retiring));
    assert!(table.teardown(other).is_some() == eligible);
    assert!(table.last_release(old) == Some(retiring));

    kani::cover!(retiring == 1 && candidate == 64);
    kani::cover!(retiring == 64 && candidate == 1);
    kani::cover!(retiring == u64::MAX && candidate == u64::MAX - 1);
    kani::cover!(candidate == u64::MAX && eligible && retiring > 64);
    kani::cover!(eligible && old.slot() == 32 && other.slot() == 33);
    kani::cover!(candidate == 0 && !separate);
    kani::cover!(retiring == candidate);
    kani::cover!(!separate && candidate > retiring);
    kani::cover!(!separate && candidate != 0 && candidate < retiring);
}

#[kani::proof]
#[kani::unwind(7)]
fn overlapping_teardowns_wait_for_their_own_media_before_reuse() {
    let left = CallHandle::new((kani::any::<u64>() & !63) | 1);
    let right = CallHandle::new((kani::any::<u64>() & !63) | 2);
    let mut table = CallTable::<2>::new();
    assert!(table.admit(left) && table.admit(right));
    let (Some(a), Some(b)) = (table.teardown(left), table.teardown(right)) else {
        assert!(false, "each live call must have a separate teardown");
        return;
    };
    let reverse: bool = kani::any();
    let (first, last, mut early, mut late) = if reverse {
        (right, left, b, a)
    } else {
        (left, right, a, b)
    };
    let candidate = CallHandle::new((kani::any::<u64>() & !63) | (first.generation() & 63));
    assert!(!table.admit(candidate));
    assert!(!table.acknowledge(first) && !table.acknowledge(last));
    for _step in early.by_ref() {}
    assert!(table.await_media(early));
    assert!(!table.acknowledge(last));
    for _step in late.by_ref() {}
    let together: bool = kani::any();
    let deferred = if together {
        assert!(table.await_media(late));
        None
    } else {
        Some(late)
    };
    assert!(!table.admit(candidate));
    assert!(table.acknowledge(first));
    let reuse = candidate.generation() > first.generation();
    assert!(table.admit(candidate) == reuse);
    if let Some(receipt) = deferred {
        assert!(table.await_media(receipt));
    }
    if reuse {
        let Some(mut replacement) = table.teardown(candidate) else {
            assert!(false, "the new occupant must still be live");
            return;
        };
        for _step in replacement.by_ref() {}
        assert!(table.await_media(replacement));
    }
    assert!(!table.acknowledge(first));
    assert!(table.acknowledge(last));
    assert!(!table.acknowledge(last));
    assert!(table.acknowledge(candidate) == reuse);
    assert!(!table.acknowledge(candidate));
    assert!(!table.admit(last) && !table.admit(first) && !table.admit(candidate));
    let probe: u64 = kani::any();
    let same_slot = |handle: CallHandle| probe % 64 == handle.generation() % 64;
    let available = (same_slot(last) && probe > last.generation())
        || (same_slot(first) && probe > first.generation().max(candidate.generation()));
    assert!(table.available(CallHandle::new(probe)) == available);
    kani::cover!(together && reverse && reuse && available && same_slot(first));
    kani::cover!(together && !reverse && reuse);
    kani::cover!(!together && reverse && reuse);
    kani::cover!(!together && !reverse && reuse);
    kani::cover!(first == candidate && together);
    kani::cover!(first > candidate && !together);
    kani::cover!(left.generation() == 1 && right.generation() == 2 && candidate.generation() == 65);
    kani::cover!(first.generation() == u64::MAX - 61 && candidate < first);
    kani::cover!(candidate.generation() == u64::MAX - 62 && reuse && last > candidate);
}
