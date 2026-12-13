use crate::Wake;

fn arbitrary_wake() -> Wake {
    match kani::any::<Option<u64>>() {
        Some(at) => Wake::At(at),
        None if kani::any() => Wake::Now,
        None => Wake::Idle,
    }
}

fn due(wake: Wake, now: u64) -> bool {
    match wake {
        Wake::Now => true,
        Wake::At(at) => now >= at,
        Wake::Idle => false,
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn every_wake_merge_preserves_the_first_due_event() {
    let a = arbitrary_wake();
    let b = arbitrary_wake();
    let c = arbitrary_wake();
    let now: u64 = kani::any();
    let first = a.earliest(b);
    assert!(first == a || first == b);
    assert!(due(first, now) == (due(a, now) || due(b, now)));
    assert!(a.earliest(Wake::Idle) == a);
    assert!(a.earliest(Wake::Now) == Wake::Now);
    assert!(a.earliest(a) == a);
    assert!(b.earliest(a) == first);
    assert!(first.earliest(c) == a.earliest(b.earliest(c)));
    kani::cover!(a == Wake::At(0) && b == Wake::Now && first == Wake::Now);
    kani::cover!(a == Wake::Idle && first == Wake::At(u64::MAX));
    kani::cover!(due(b, now) && !due(a, now) && first == b);
    kani::cover!(first == Wake::Idle);
}
