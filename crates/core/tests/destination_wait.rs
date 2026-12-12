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
