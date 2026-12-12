use rusterisk_core::{DialForkError, ForwardAction, ForwardWait, Wake};

#[test]
fn only_a_complete_group_can_start_and_waiting_never_restarts_its_timer(
) -> Result<(), DialForkError> {
    let plan = ForwardWait::new(2, 23, 15)?;
    assert_eq!(plan.required(), 2);
    assert_eq!(plan.wake(0, 2), Wake::At(15_023));
    let ForwardAction::Wait(plan) = plan.decide(23, 0, 2) else {
        return Err(DialForkError::Capacity);
    };
    assert_eq!(plan.wake(1, 1), Wake::At(15_023));
    let ForwardAction::Wait(plan) = plan.decide(5_000, 1, 1) else {
        return Err(DialForkError::Capacity);
    };
    assert_eq!(plan.wake(2, 0), Wake::Now);
    assert!(matches!(
        plan.decide(15_022, 2, 0),
        ForwardAction::Ring { since: 23 }
    ));
    Ok(())
}

#[test]
fn active_phones_and_expired_time_never_count_as_available() -> Result<(), DialForkError> {
    let full = ForwardWait::new(16, 10, 1)?;
    assert_eq!(full.wake(8, 7), Wake::Now);
    assert!(matches!(full.decide(10, 8, 7), ForwardAction::Congestion));
    for now in [1010, 1011, u64::MAX] {
        for (available, releasing) in [(0, 16), (15, 1), (16, 0), (64, 0)] {
            let plan = ForwardWait::new(16, 10, 1)?;
            assert!(matches!(
                plan.decide(now, available, releasing),
                ForwardAction::Congestion
            ));
        }
    }
    Ok(())
}

#[test]
fn full_sized_groups_and_exact_clock_limits_are_valid() -> Result<(), DialForkError> {
    for required in [0, 17, usize::MAX] {
        assert!(matches!(
            ForwardWait::new(required, 0, 1),
            Err(DialForkError::Capacity)
        ));
    }
    let since = u64::MAX - u64::from(u16::MAX) * 1000;
    assert!(matches!(
        ForwardWait::new(1, since + 1, u16::MAX),
        Err(DialForkError::Clock)
    ));
    let last = ForwardWait::new(16, since, u16::MAX)?;
    assert_eq!(last.wake(15, 1), Wake::At(u64::MAX));
    assert!(
        matches!(last.decide(u64::MAX - 1, 17, usize::MAX), ForwardAction::Ring { since: start } if start == since)
    );
    let one = ForwardWait::new(1, 0, 1)?;
    assert!(matches!(one.decide(0, 0, 2), ForwardAction::Wait(_)));
    Ok(())
}
