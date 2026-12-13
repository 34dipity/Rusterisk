use rusterisk_core::{DestinationAction, DestinationEvent, DestinationWait, Wake};

#[test]
fn only_one_choice_before_the_deadline_can_start_a_call() {
    use DestinationAction::{Accept, Fallback, Ignore};
    use DestinationEvent::{Choice, Disconnected, Tick};
    for (now, event, expected) in [
        (23, Disconnected, Fallback),
        (5_022, Choice, Accept),
        (5_023, Choice, Fallback),
        (5_023, Tick, Fallback),
        (5_024, Disconnected, Fallback),
    ] {
        let mut route = DestinationWait::new(23, 5);
        assert_eq!(route.wake(), Wake::At(5_023));
        assert_eq!(route.observe(23, Tick), Ignore);
        assert_eq!(route.observe(now, event), expected);
        assert_eq!(route.wake(), Wake::Idle);
        for late in [Choice, Disconnected, Tick] {
            assert_eq!(route.observe(9_000, late), Ignore);
        }
    }
}

#[test]
fn cancellation_stops_the_wait_even_at_the_exact_deadline() {
    for at in [0, 5_000, 5_001] {
        let mut wait = DestinationWait::new(0, 5);
        assert_eq!(
            wait.observe(at, DestinationEvent::Cancelled),
            DestinationAction::Ignore
        );
        assert_eq!(wait.wake(), Wake::Idle);
        assert_eq!(
            wait.observe(at, DestinationEvent::Choice),
            DestinationAction::Ignore
        );
        assert_eq!(
            wait.observe(at, DestinationEvent::Disconnected),
            DestinationAction::Ignore
        );
    }
}

#[test]
fn a_disconnected_offer_waits_for_admission_and_only_rings_once() {
    let mut wait = DestinationWait::new(23, 5);
    assert!(!wait.fallback_queued());
    assert!(!wait.queue_fallback_if_due(24, true));
    assert_eq!(wait.wake(), Wake::At(5_023));
    assert!(wait.queue_fallback_if_due(25, false));
    assert_eq!(wait.wake(), Wake::Now);
    assert!(wait.fallback_queued());
    assert!(wait.queue_fallback_if_due(26, true));
    assert_eq!(wait.wake(), Wake::Now);
    assert_eq!(
        wait.observe(27, DestinationEvent::Tick),
        DestinationAction::Fallback
    );
    assert_eq!(wait.wake(), Wake::Idle);
    assert!(!wait.fallback_queued());
    assert!(!wait.queue_fallback_if_due(5_023, false));
    assert_eq!(
        wait.observe(5_024, DestinationEvent::Choice),
        DestinationAction::Ignore
    );
}

#[test]
fn a_lost_stream_needs_one_turn_even_when_dispatch_must_wait() {
    for paused in [false, true] {
        let mut wait = DestinationWait::new(7, 5);
        assert_eq!(wait.wake_for_stream(true, paused), Wake::At(5_007));
        assert_eq!(wait.wake_for_stream(false, paused), Wake::Now);
        assert!(wait.queue_fallback_if_due(8, false));
        for connected in [false, true] {
            assert_eq!(wait.wake_for_stream(connected, true), Wake::Idle);
            assert_eq!(wait.wake_for_stream(connected, false), Wake::Now);
        }
        assert_eq!(wait.take_fallback(), Some(8));
        assert_eq!(wait.wake_for_stream(false, paused), Wake::Idle);
        assert_eq!(wait.wake_for_stream(true, paused), Wake::Idle);
    }
}

#[test]
fn a_stream_closure_selects_only_the_matching_apps_pending_offer() {
    let mut wait = DestinationWait::new(12, 5);
    assert!(!wait.queue_for_closed_stream(40, "desk", "support"));
    assert_eq!(wait.wake(), Wake::At(5_012));
    assert!(wait.queue_for_closed_stream(44, "desk", "desk"));
    assert_eq!(wait.take_fallback(), Some(44));
    assert!(!wait.queue_for_closed_stream(45, "desk", "desk"));
    let mut due = DestinationWait::new(12, 5);
    assert!(!due.queue_for_closed_stream(5_012, "desk", "support"));
    assert_eq!(due.take_fallback(), None);
    assert!(due.queue_for_closed_stream(5_013, "desk", "desk"));
    assert_eq!(due.take_fallback(), Some(5_012));
}

#[test]
fn a_second_closure_never_announces_or_retimes_an_existing_fallback() {
    let mut wait = DestinationWait::new(12, 5);
    assert!(wait.queue_for_closed_stream(35, 17, 17));
    assert!(!wait.queue_for_closed_stream(36, 17, 17));
    assert!(!wait.queue_for_closed_stream(37, 17, 18));
    assert_eq!(wait.take_fallback(), Some(35));
    let mut expired = DestinationWait::new(12, 5);
    assert!(expired.queue_fallback_if_due(5_013, true));
    assert!(!expired.queue_for_closed_stream(5_014, 17, 17));
    assert_eq!(expired.take_fallback(), Some(5_012));
    let mut cancelled = DestinationWait::new(12, 5);
    assert_eq!(
        cancelled.observe(34, DestinationEvent::Cancelled),
        DestinationAction::Ignore
    );
    assert!(!cancelled.queue_for_closed_stream(35, 17, 17));
    assert_eq!(cancelled.take_fallback(), None);
}

#[test]
fn reading_a_due_time_never_consumes_or_advances_the_choice() {
    let mut wait = DestinationWait::new(12, 5);
    assert_eq!(wait.fallback_time(5_011, true), None);
    assert_eq!(wait.fallback_time(5_012, true), Some(5_012));
    assert_eq!(wait.fallback_time(5_013, true), Some(5_012));
    assert_eq!(wait.fallback_time(5_014, false), Some(5_012));
    assert_eq!(wait.wake(), Wake::At(5_012));
    assert_eq!(wait.take_fallback(), None);
    assert_eq!(wait.fallback_time(5_015, true), Some(5_012));
    assert!(wait.queue_fallback_if_due(5_016, true));
    assert_eq!(wait.fallback_time(5_017, true), Some(5_012));
    assert_eq!(wait.take_fallback(), Some(5_012));
    assert_eq!(wait.fallback_time(5_018, false), None);

    let mut early = DestinationWait::new(12, 5);
    assert_eq!(early.fallback_time(13, false), Some(13));
    assert!(early.queue_for_closed_stream(13, 1, 1));
    assert_eq!(early.fallback_time(14, true), Some(13));
    assert_eq!(early.fallback_time(u64::MAX, false), Some(13));
    assert_eq!(early.take_fallback(), Some(13));
}

#[test]
fn dispatch_takes_the_first_disconnect_time_once() {
    let mut wait = DestinationWait::new(23, 5);
    assert_eq!(wait.take_fallback(), None);
    assert_eq!(wait.wake(), Wake::At(5_023));
    assert!(wait.queue_fallback_if_due(25, false));
    assert!(wait.queue_fallback_if_due(26, true));
    assert!(wait.queue_fallback_if_due(6_000, false));
    assert_eq!(wait.take_fallback(), Some(25));
    assert_eq!(wait.wake(), Wake::Idle);
    assert!(!wait.fallback_queued());
    assert_eq!(wait.take_fallback(), None);
    assert_eq!(
        wait.observe(6_001, DestinationEvent::Choice),
        DestinationAction::Ignore
    );
}

#[test]
fn a_late_wake_never_moves_the_fallback_past_the_app_deadline() {
    for connected in [true, false] {
        for now in [5_023, 5_024, u64::MAX] {
            let mut wait = DestinationWait::new(23, 5);
            assert!(!wait.queue_fallback_if_due(5_022, true));
            assert!(wait.queue_fallback_if_due(now, connected));
            assert_eq!(wait.take_fallback(), Some(5_023));
            assert_eq!(wait.take_fallback(), None);
        }
    }
    let mut wait = DestinationWait::new(u64::MAX - 1, 5);
    assert!(!wait.queue_fallback_if_due(u64::MAX - 1, true));
    assert!(wait.queue_fallback_if_due(u64::MAX, true));
    assert_eq!(wait.take_fallback(), Some(u64::MAX));
}

#[test]
fn expiry_commits_only_the_fallback_unless_the_caller_cancels() {
    for (event, expected) in [
        (DestinationEvent::Choice, DestinationAction::Fallback),
        (DestinationEvent::Cancelled, DestinationAction::Ignore),
        (DestinationEvent::Disconnected, DestinationAction::Fallback),
    ] {
        let mut wait = DestinationWait::new(23, 5);
        assert!(!wait.queue_fallback_if_due(5_022, true));
        assert!(wait.queue_fallback_if_due(5_023, true));
        assert_eq!(wait.wake(), Wake::Now);
        assert_eq!(wait.observe(5_024, event), expected);
        assert_eq!(wait.take_fallback(), None);
        assert_eq!(wait.wake(), Wake::Idle);
        assert!(!wait.queue_fallback_if_due(5_025, false));
    }
}
