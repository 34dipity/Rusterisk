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
