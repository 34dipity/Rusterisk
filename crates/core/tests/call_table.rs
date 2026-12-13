use rusterisk_core::{CallHandle, CallTable, TeardownStep};

#[test]
fn only_a_completed_teardown_and_matching_media_acknowledgement_release_a_slot(
) -> Result<(), &'static str> {
    let mut table = CallTable::<1>::new();
    let first = CallHandle::new(1);
    let second = CallHandle::new(65);
    assert!(!table.admit(CallHandle::new(0)));
    assert!(!table.admit(CallHandle::new(2)));
    assert!(table.available(first));
    assert!(table.admit(first));
    assert!(!table.admit(first));
    assert!(!table.acknowledge(first));
    assert!(table.teardown(second).is_none());
    let mut cleanup = table.teardown(first).ok_or("missing teardown")?;
    assert!(table.teardown(first).is_none());
    assert!(!table.available(second));
    for step in [
        TeardownStep::Admissions,
        TeardownStep::Participants,
        TeardownStep::Recordings,
        TeardownStep::Dial,
        TeardownStep::Media,
    ] {
        assert!(!table.acknowledge(first));
        assert_eq!(cleanup.next(), Some(step));
    }
    assert_eq!(cleanup.next(), None);
    assert!(table.await_media(cleanup));
    assert!(!table.acknowledge(second));
    assert!(!table.admit(second));
    assert!(table.acknowledge(first));
    assert!(!table.acknowledge(first));
    assert!(!table.available(first));
    assert!(table.admit(second));
    assert!(table.teardown(first).is_none());
    assert!(!table.acknowledge(first));
    assert!(!table.available(CallHandle::new(129)));
    Ok(())
}

#[test]
fn partial_teardown_cannot_authorize_slot_reuse() -> Result<(), &'static str> {
    let mut table = CallTable::<1>::new();
    let key = CallHandle::new(1);
    assert!(table.admit(key));
    let mut cleanup = table.teardown(key).ok_or("missing teardown")?;
    assert_eq!(cleanup.next(), Some(TeardownStep::Admissions));
    assert!(!table.await_media(cleanup));
    assert!(!table.acknowledge(key));
    assert!(!table.available(CallHandle::new(65)));
    Ok(())
}

#[test]
fn every_slot_keeps_its_last_generation_after_saturation() -> Result<(), &'static str> {
    let mut table = CallTable::<64>::new();
    for generation in 1..=64 {
        let key = CallHandle::new(generation);
        assert!(table.available(key));
        assert!(table.admit(key));
        assert!(!table.available(CallHandle::new(generation + 64)));
    }
    for generation in 1..=64 {
        let key = CallHandle::new(generation);
        let last = CallHandle::new(u64::MAX - (63 - generation % 64));
        assert_eq!(key.slot(), last.slot());
        assert!(!table.admit(last));
        let mut cleanup = table.teardown(key).ok_or("missing teardown")?;
        for _step in cleanup.by_ref() {}
        assert!(table.await_media(cleanup));
        assert!(!table.acknowledge(last));
        assert!(table.acknowledge(key));
        assert!(table.admit(last));
        assert!(!table.acknowledge(key));
        let mut cleanup = table.teardown(last).ok_or("missing replacement teardown")?;
        for _step in cleanup.by_ref() {}
        assert!(table.await_media(cleanup));
        assert!(table.acknowledge(last));
        assert!(!table.admit(last));
        assert!(!table.admit(key));
    }
    Ok(())
}

fn completed_teardown(key: CallHandle) -> Result<rusterisk_core::Teardown, &'static str> {
    let mut source = CallTable::<64>::new();
    assert!(source.admit(key));
    let mut cleanup = source.teardown(key).ok_or("missing teardown")?;
    for _step in cleanup.by_ref() {}
    Ok(cleanup)
}

#[test]
fn a_completed_teardown_needs_an_ending_slot_with_the_same_generation() -> Result<(), &'static str>
{
    let mut table = CallTable::<1>::new();
    let current = CallHandle::new(65);
    let stale = CallHandle::new(1);
    assert!(!table.await_media(completed_teardown(stale)?));
    assert!(table.admit(current));
    assert!(!table.await_media(completed_teardown(current)?));
    assert!(!table.acknowledge(current));
    let mut cleanup = table
        .teardown(current)
        .ok_or("live call lost its teardown")?;
    for _step in cleanup.by_ref() {}
    assert!(!table.await_media(completed_teardown(stale)?));
    assert!(!table.acknowledge(stale));
    assert!(table.await_media(cleanup));
    assert!(!table.await_media(completed_teardown(current)?));
    assert!(table.acknowledge(current));
    Ok(())
}

#[test]
fn a_smaller_table_refuses_every_step_outside_its_capacity() -> Result<(), &'static str> {
    let mut table = CallTable::<1>::new();
    let live = CallHandle::new(1);
    assert!(table.admit(live));
    for generation in 2..=64 {
        let outside = CallHandle::new(generation);
        assert!(!table.available(outside));
        assert!(!table.admit(outside));
        assert!(table.teardown(outside).is_none());
        assert!(!table.await_media(completed_teardown(outside)?));
        assert!(!table.acknowledge(outside));
    }
    assert!(table.teardown(live).is_some());
    Ok(())
}
