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
#[kani::unwind(7)]
fn media_acknowledgement_allows_only_a_newer_generation_in_the_same_slot() {
    let generation = kani::any::<u64>().max(1);
    let next = (kani::any::<u64>() & !63) | (generation & 63);
    let current = CallHandle::new(generation);
    let candidate = CallHandle::new(next);
    let mut table = CallTable::<64>::new();
    assert!(candidate.slot() == current.slot());
    assert!(table.admit(current));
    let Some(mut teardown) = table.teardown(current) else {
        assert!(false, "live call must own its teardown");
        return;
    };
    for _step in teardown.by_ref() {}
    assert!(table.await_media(teardown));
    assert!(!table.available(candidate));
    if current != candidate {
        assert!(!table.acknowledge(candidate));
    }
    assert!(table.acknowledge(current));
    assert!(!table.acknowledge(current));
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
