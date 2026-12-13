use rusterisk_core::{DialFork, DialForkError, DialForkOutcome, DialForkState, DialToken};

#[test]
fn the_first_answer_selects_one_winner_and_releases_every_other_branch() -> Result<(), DialForkError>
{
    let token = DialToken::new(1, 1);
    for count in 1..=16 {
        for winner in 0..count {
            let mut fork = DialFork::new(token, count, 0, Some(100))?;
            let decision = fork.answer(token, winner, 1)?;
            assert_eq!(decision.outcome, DialForkOutcome::Connect { winner });
            let all = u16::MAX >> (16 - count);
            assert_eq!(decision.release, all & !(1 << winner));
            assert_eq!(fork.state(), DialForkState::Bridged { winner });
            assert_eq!(fork.answer(token, winner, 2)?.release, 0);
            for other in 0..count {
                if other != winner {
                    let late = fork.answer(token, other, 2)?;
                    assert_eq!(late.outcome, DialForkOutcome::Pending);
                    assert_eq!(late.release, 1 << other);
                    assert_eq!(fork.state(), DialForkState::Bridged { winner });
                }
            }
            let ended = fork.failed(token, winner, 3)?;
            assert_eq!(ended.outcome, DialForkOutcome::End);
            assert_eq!(ended.release, 1 << winner);
            let terminal = fork;
            fork.answer(token, winner, 4)?;
            fork.tick(u64::MAX);
            fork.cancel();
            assert_eq!(fork, terminal);
        }
    }
    Ok(())
}

#[test]
fn failures_and_timeouts_advance_once_and_failed_branches_cannot_win() -> Result<(), DialForkError>
{
    let token = DialToken::new(1, 1);
    let mut fork = DialFork::new(token, 2, 10, Some(100))?;
    assert_eq!(fork.failed(token, 0, 11)?.outcome, DialForkOutcome::Pending);
    assert_eq!(fork.answer(token, 0, 12)?.release, 1);
    assert_eq!(fork.state(), DialForkState::Dialing { pending: 2 });
    assert_eq!(fork.tick(109).outcome, DialForkOutcome::Pending);
    let timeout = fork.tick(110);
    assert_eq!(timeout.release, 2);
    assert_eq!(timeout.outcome, DialForkOutcome::Continue);
    assert_eq!(fork.tick(111).outcome, DialForkOutcome::Pending);
    assert_eq!(fork.answer(token, 1, 111)?.release, 2);
    assert_eq!(fork.state(), DialForkState::Ended);
    let mut all_failed = DialFork::new(token, 2, 0, None)?;
    all_failed.failed(token, 1, 0)?;
    assert_eq!(
        all_failed.failed(token, 0, 1)?.outcome,
        DialForkOutcome::Continue
    );
    assert_eq!(
        all_failed.failed(token, 0, 2)?.outcome,
        DialForkOutcome::Pending
    );
    Ok(())
}

#[test]
fn cancelling_a_connected_group_releases_its_only_winner_once() -> Result<(), DialForkError> {
    let token = DialToken::new(27, 2);
    for winner in 0..16 {
        let mut fork = DialFork::new(token, 16, 0, Some(100))?;
        let accepted = fork.answer(token, winner, 99)?;
        let cancelled = fork.cancel();
        assert_eq!(cancelled.outcome, DialForkOutcome::End);
        assert_eq!(cancelled.release, 1 << winner);
        assert_eq!(accepted.release & cancelled.release, 0);
        assert_eq!(accepted.release | cancelled.release, u16::MAX);
        assert_eq!(fork.state(), DialForkState::Ended);
        assert_eq!(fork.cancel().release, 0);
    }
    Ok(())
}

#[test]
fn a_late_failure_releases_only_the_losing_phone() -> Result<(), DialForkError> {
    let token = DialToken::new(5, 12);
    for winner in 0..16 {
        let mut connected = DialFork::new(token, 16, 0, Some(10))?;
        connected.answer(token, winner, 9)?;
        for other in 0..16 {
            if other == winner {
                continue;
            }
            let before = connected;
            let late = connected.failed(token, other, 10)?;
            assert_eq!(late.release, 1 << other);
            assert_eq!(late.outcome, DialForkOutcome::Pending);
            assert_eq!(connected, before);
        }
        assert_eq!(
            connected.failed(token, winner, 11)?.outcome,
            DialForkOutcome::End
        );
    }
    Ok(())
}

#[test]
fn an_expiring_reply_releases_the_sender_and_every_pending_branch() -> Result<(), DialForkError> {
    let token = DialToken::new(7, 9);
    for count in 1..=16 {
        let all = u16::MAX >> (16 - count);
        for branch in 0..count {
            let bit = 1_u16 << branch;
            let mut pending = DialFork::new(token, count, 10, Some(100))?;
            for already_failed in [false, true] {
                if already_failed {
                    if count == 1 {
                        continue;
                    }
                    assert_eq!(pending.failed(token, branch, 109)?.release, bit);
                }
                let mut answer = pending;
                let mut failure = pending;
                for decision in [
                    answer.answer(token, branch, 110)?,
                    failure.failed(token, branch, 110)?,
                ] {
                    assert_eq!(decision.outcome, DialForkOutcome::Continue);
                    assert_eq!(decision.release, all);
                }
                for mut finished in [answer, failure] {
                    assert_eq!(finished.state(), DialForkState::Ended);
                    assert_eq!(finished.tick(111).release, 0);
                    assert_eq!(finished.cancel().release, 0);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn foreign_tokens_and_invalid_branches_leave_ownership_unchanged() -> Result<(), DialForkError> {
    let own = DialToken::new(1, 1);
    let foreign = DialToken::new(2, 1);
    assert_eq!(DialFork::new(own, 0, 0, None), Err(DialForkError::Capacity));
    assert_eq!(
        DialFork::new(own, 17, 0, None),
        Err(DialForkError::Capacity)
    );
    assert_eq!(
        DialFork::new(own, 1, u64::MAX, Some(1)),
        Err(DialForkError::Clock)
    );
    let mut fork = DialFork::new(own, 2, 0, None)?;
    let before = fork;
    assert_eq!(fork.answer(foreign, 0, 0), Err(DialForkError::Stale));
    assert_eq!(fork.failed(foreign, 0, 0), Err(DialForkError::Stale));
    assert_eq!(fork.answer(own, 2, 0), Err(DialForkError::Branch));
    assert_eq!(fork, before);
    let cancelled = fork.cancel();
    assert_eq!(cancelled.release, 3);
    assert_eq!(cancelled.outcome, DialForkOutcome::End);
    let terminal = fork;
    fork.answer(own, 0, u64::MAX)?;
    assert_eq!(fork, terminal);
    Ok(())
}

#[test]
fn replies_from_an_earlier_destination_do_not_answer_a_forwarded_call() -> Result<(), DialForkError>
{
    let first = DialToken::new(19, 1);
    let forwarded = DialToken::new(19, 2);
    let mut fork = DialFork::new(forwarded, 1, 5000, Some(15_000))?;
    assert_eq!(fork.answer(first, 0, 5001), Err(DialForkError::Stale));
    assert_eq!(fork.failed(first, 0, 5002), Err(DialForkError::Stale));
    assert_eq!(
        fork.answer(forwarded, 0, 5003)?.outcome,
        DialForkOutcome::Connect { winner: 0 }
    );
    Ok(())
}
