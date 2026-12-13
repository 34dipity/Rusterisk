use rusterisk_core::{
    Call, CallEvent, CallState, Transfer, TransferDecision, TransferError, TransferOutcome,
    TransferState, TransferToken,
};

fn participant(generation: u64, bridge: u64) -> Result<Call, String> {
    Call::outgoing(generation)
        .apply(CallEvent::Answer)
        .call()
        .join(bridge)
        .map_err(|error| format!("{error:?}"))
}

#[test]
fn request_rejection_and_target_failure_have_different_replies() {
    use rusterisk_core::{
        TransferProgress as Event, TransferReply as Reply,
        TransferSubscription::{Notify, Suppressed},
    };

    for (event, subscribed, suppressed) in [
        (Event::Rejected(7), Reply::Refuse(7), Reply::Refuse(7)),
        (Event::Trying, Reply::Subscribe, Reply::Wait),
        (Event::HandedOff, Reply::Subscribe, Reply::Accept),
        (Event::Ringing, Reply::Subscribe, Reply::Accept),
        (Event::Answered, Reply::Subscribe, Reply::Accept),
        (Event::Failed(9), Reply::Subscribe, Reply::Refuse(9)),
    ] {
        assert_eq!(event.reply(Notify), subscribed);
        assert_eq!(event.reply(Suppressed), suppressed);
    }
}

#[test]
fn subscribed_progress_preserves_the_failure_and_the_handoff_policy() {
    use rusterisk_core::{
        TransferProgress as Event, TransferReport as Report,
        TransferTracking::{UntilAnswer, UntilHandoff},
    };
    for (event, expected) in [
        (Event::Rejected(1), Report::Failed(1)),
        (Event::Trying, Report::Unchanged),
        (Event::Ringing, Report::Ringing),
        (Event::Answered, Report::Succeeded),
        (Event::Failed(2), Report::Failed(2)),
    ] {
        assert_eq!(event.report(UntilAnswer), expected);
        assert_eq!(event.report(UntilHandoff), expected);
    }
    let handoff = Event::<u8>::HandedOff;
    assert_eq!(handoff.report(UntilAnswer), Report::Unchanged);
    assert_eq!(handoff.report(UntilHandoff), Report::Succeeded);
}

#[test]
fn transfer_admission_wakes_for_trying_then_expires_before_timer_f() -> Result<(), String> {
    use rusterisk_core::{AdmissionStatus, TransferAdmission};
    assert_eq!(TransferAdmission::TRANSACTION_MS, 32_000);
    for received in [0, 42, u64::MAX - 31_500] {
        let timer = TransferAdmission::start(received).ok_or("admission")?;
        assert_eq!(timer.wake(false), received + 3500);
        assert_eq!(timer.wake(true), received + 31_500);
        assert_eq!(timer.status(received + 3499), AdmissionStatus::Waiting);
        for delay_ms in [3500, 7000, 31_499] {
            assert_eq!(
                timer.status(received + delay_ms),
                AdmissionStatus::Trying { delay_ms }
            );
        }
        assert_eq!(timer.status(received + 31_500), AdmissionStatus::Expired);
        assert_eq!(timer.status(u64::MAX), AdmissionStatus::Expired);
    }
    assert_eq!(TransferAdmission::start(u64::MAX - 31_499), None);
    Ok(())
}

#[test]
fn transfer_progress_waits_for_its_wake_and_never_extends_expiry() -> Result<(), String> {
    use rusterisk_core::{
        TransferNotice as Notice, TransferProvisional as Stage, TransferReport as Report,
        TransferSchedule as Schedule, Wake,
    };

    assert!(Schedule::start(0, 0).is_none());
    assert!(Schedule::start(u64::MAX - 999, 1).is_none());
    let active = Schedule::start(10, 3).ok_or("missing transfer schedule")?;
    assert_eq!(active.current(), Stage::Trying);
    assert_eq!(active.wake(), Wake::At(3010));
    let Notice::Wait(queued) = active.advance(11, Report::<u8>::Ringing) else {
        return Err("early ringing escaped the rate limit".into());
    };
    assert_eq!(queued.current(), Stage::Ringing);
    assert_eq!(queued.wake(), Wake::At(1010));
    assert_eq!(
        queued.advance(1009, Report::<u8>::Ringing),
        Notice::Wait(queued)
    );
    assert_eq!(queued.advance(1010, Report::Failed(17)), Notice::Failed(17));
    let Notice::Ringing { next, remaining_ms } = queued.advance(1010, Report::<u8>::Unchanged)
    else {
        return Err("ringing missed its deadline".into());
    };
    assert_eq!(remaining_ms, 2000);
    assert_eq!(next.wake(), Wake::At(3010));
    assert_eq!(
        next.advance(2011, Report::<u8>::Ringing),
        Notice::Wait(next)
    );
    assert_eq!(
        next.advance(3009, Report::<u8>::Succeeded),
        Notice::Succeeded
    );
    assert_eq!(
        next.advance(3010, Report::<u8>::Succeeded),
        Notice::Expired(Stage::Ringing)
    );
    assert_eq!(
        active.advance(3010, Report::Failed(1)),
        Notice::Expired(Stage::Trying)
    );
    Ok(())
}

#[test]
fn refreshing_a_live_subscription_reports_pending_ringing_once() -> Result<(), String> {
    use rusterisk_core::{
        TransferNotice, TransferProvisional, TransferReport, TransferSchedule, Wake,
    };
    let start = TransferSchedule::start(10, 1).ok_or("missing schedule")?;
    assert!(start.live(1009));
    assert!(!start.live(1010));
    assert!(start.refresh(11, 0).is_none());
    assert!(start.refresh(1010, 1).is_none());
    let TransferNotice::Wait(queued) = start.advance(11, TransferReport::<u8>::Ringing) else {
        return Err("ringing was due too soon".into());
    };
    assert_eq!(
        queued.advance(1010, TransferReport::<u8>::Unchanged),
        TransferNotice::Expired(TransferProvisional::Ringing)
    );
    let renewed = queued.refresh(1009, 3).ok_or("refresh failed")?;
    assert_eq!(renewed.current(), TransferProvisional::Ringing);
    assert_eq!(renewed.wake(), Wake::At(4009));
    assert_eq!(
        renewed.advance(2009, TransferReport::<u8>::Ringing),
        TransferNotice::Wait(renewed)
    );
    let end = TransferSchedule::start(u64::MAX - 1000, 1).ok_or("last full second")?;
    assert_eq!(end.wake(), Wake::At(u64::MAX));
    assert!(end.refresh(u64::MAX - 999, 1).is_none());
    Ok(())
}

#[test]
fn transfer_detaches_only_the_current_answered_pair_and_preserves_call_media() -> Result<(), String>
{
    let transferor = participant(11, 30)?.connect_media().call();
    let transferee = participant(12, 30)?.connect_media().call();
    let start = Transfer::begin(TransferToken::new(20), transferor, transferee)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(start.release_bridge, 30);
    assert_eq!(start.transferor.generation(), 11);
    assert_eq!(start.transferee.generation(), 12);
    for (before, after) in [
        (transferor, start.transferor),
        (transferee, start.transferee),
    ] {
        assert_eq!(after.state(), CallState::Up);
        assert_eq!(after.bridge(), None);
        assert_eq!(after.media(), before.media());
        assert_eq!(after.media_connection(), before.media_connection());
        assert_eq!(after.audio_gate(), before.audio_gate());
    }
    assert_eq!(start.transfer.state(), TransferState::Proceeding);
    assert_eq!(
        Transfer::begin(TransferToken::new(21), start.transferor, start.transferee),
        Err(TransferError::Bridge)
    );
    Ok(())
}

#[test]
fn transfer_requires_distinct_live_participants_in_one_bridge() -> Result<(), String> {
    let token = TransferToken::new(20);
    let left = participant(11, 30)?;
    let right = participant(12, 30)?;
    assert_eq!(
        Transfer::begin(token, left, left),
        Err(TransferError::Participants)
    );
    assert_eq!(
        Transfer::begin(token, left, participant(12, 31)?),
        Err(TransferError::Bridge)
    );
    for call in [
        Call::outgoing(11),
        Call::outgoing(11).apply(CallEvent::Ring).call(),
        left.apply(CallEvent::Hangup).call(),
    ] {
        assert_eq!(
            Transfer::begin(token, call, right),
            Err(TransferError::NotAnswered)
        );
        assert_eq!(
            Transfer::begin(token, right, call),
            Err(TransferError::NotAnswered)
        );
    }
    Ok(())
}

#[test]
fn a_failed_transfer_can_reconnect_the_original_legs_only_once() -> Result<(), String> {
    let token = TransferToken::new(20);
    let source = participant(11, 30)?
        .connect_media()
        .call()
        .hold()
        .map_err(|error| format!("{error:?}"))?;
    let peer = participant(12, 30)?.connect_media().call();
    let mut start = Transfer::begin(token, source, peer).map_err(|error| format!("{error:?}"))?;
    let (left, right) = (start.transferor, start.transferee);
    for (current, bridge, a, b) in [
        (TransferToken::new(21), 31, left, right),
        (token, 30, left, right),
        (token, 31, right, left),
        (token, 31, left.apply(CallEvent::Hangup).call(), right),
        (token, 31, left, right.apply(CallEvent::Hangup).call()),
        (
            token,
            31,
            left,
            participant(13, 32)?
                .leave(32)
                .map_err(|e| format!("{e:?}"))?,
        ),
        (token, 31, participant(11, 32)?, right),
    ] {
        assert_eq!(start.transfer.recover(current, bridge, a, b), None);
        assert_eq!(start.transfer.state(), TransferState::Proceeding);
    }
    let (recovered, other) = start
        .transfer
        .recover(token, 31, left, right)
        .ok_or("recovery refused")?;
    assert_eq!(recovered.bridge(), Some(31));
    assert_eq!(other.bridge(), Some(31));
    assert_eq!(recovered.media(), source.media());
    assert_eq!(other.media_connection(), peer.media_connection());
    assert_eq!(
        start.transfer.state(),
        TransferState::Finished(TransferOutcome::Failed)
    );
    assert_eq!(start.transfer.recover(token, 32, left, right), None);
    assert_eq!(
        start.transfer.finish(token, TransferOutcome::Succeeded),
        TransferDecision::Ignore
    );
    Ok(())
}

#[test]
fn transfer_progress_survives_the_transferor_and_closes_only_its_own_monitor() -> Result<(), String>
{
    let token = TransferToken::new(20);
    let mut transfer = Transfer::begin(token, participant(11, 30)?, participant(12, 30)?)
        .map_err(|error| format!("{error:?}"))?
        .transfer;
    assert_eq!(
        transfer.participant_ended(token, 11),
        TransferDecision::Ignore
    );
    assert_eq!(
        transfer.participant_ended(token, 13),
        TransferDecision::Ignore
    );
    assert_eq!(
        transfer.finish(TransferToken::new(21), TransferOutcome::Succeeded),
        TransferDecision::Ignore
    );
    assert_eq!(transfer.state(), TransferState::Proceeding);
    assert_eq!(
        transfer.finish(token, TransferOutcome::Succeeded),
        TransferDecision::Finished {
            outcome: TransferOutcome::Succeeded,
            release: token
        }
    );
    assert_eq!(
        transfer.state(),
        TransferState::Finished(TransferOutcome::Succeeded)
    );
    assert_eq!(
        transfer.finish(token, TransferOutcome::Failed),
        TransferDecision::Ignore
    );
    assert_eq!(
        transfer.participant_ended(token, 12),
        TransferDecision::Ignore
    );
    Ok(())
}

#[test]
fn ending_the_transferee_cancels_its_monitor_once() -> Result<(), String> {
    let token = TransferToken::new(20);
    let mut transfer = Transfer::begin(token, participant(11, 30)?, participant(12, 30)?)
        .map_err(|error| format!("{error:?}"))?
        .transfer;
    assert_eq!(
        transfer.participant_ended(TransferToken::new(21), 12),
        TransferDecision::Ignore
    );
    assert_eq!(
        transfer.participant_ended(token, 12),
        TransferDecision::Finished {
            outcome: TransferOutcome::Cancelled,
            release: token
        }
    );
    assert_eq!(
        transfer.finish(token, TransferOutcome::Succeeded),
        TransferDecision::Ignore
    );
    assert_eq!(
        transfer.participant_ended(token, 12),
        TransferDecision::Ignore
    );
    Ok(())
}

#[derive(Clone, Copy)]
enum Observation {
    Succeeded,
    Failed,
    Cancelled,
    TransferorEnded,
    TransfereeEnded,
    Stale,
}

#[test]
fn every_short_observation_sequence_releases_one_monitor_at_the_first_current_terminal_event(
) -> Result<(), String> {
    let observations = [
        Observation::Succeeded,
        Observation::Failed,
        Observation::Cancelled,
        Observation::TransferorEnded,
        Observation::TransfereeEnded,
        Observation::Stale,
    ];
    for generation in [0_u64, 1, u64::MAX] {
        let survivor = generation.wrapping_add(1);
        let token = TransferToken::new(generation);
        let other = TransferToken::new(generation ^ 1);
        for mut sequence in 0..observations.len().pow(4) {
            let mut transfer = Transfer::begin(
                token,
                participant(generation, 30)?,
                participant(survivor, 30)?,
            )
            .map_err(|error| format!("{error:?}"))?
            .transfer;
            let mut finished = None;
            let mut released = 0;
            for _ in 0..4 {
                let observation = observations[sequence % observations.len()];
                sequence /= observations.len();
                let expected = match observation {
                    Observation::Succeeded => Some(TransferOutcome::Succeeded),
                    Observation::Failed => Some(TransferOutcome::Failed),
                    Observation::Cancelled | Observation::TransfereeEnded => {
                        Some(TransferOutcome::Cancelled)
                    }
                    Observation::TransferorEnded | Observation::Stale => None,
                };
                let decision = match observation {
                    Observation::Succeeded => transfer.finish(token, TransferOutcome::Succeeded),
                    Observation::Failed => transfer.finish(token, TransferOutcome::Failed),
                    Observation::Cancelled => transfer.finish(token, TransferOutcome::Cancelled),
                    Observation::TransferorEnded => transfer.participant_ended(token, generation),
                    Observation::TransfereeEnded => transfer.participant_ended(token, survivor),
                    Observation::Stale => transfer.finish(other, TransferOutcome::Succeeded),
                };
                match (finished, expected) {
                    (None, Some(outcome)) => {
                        assert_eq!(
                            decision,
                            TransferDecision::Finished {
                                outcome,
                                release: token
                            }
                        );
                        finished = Some(outcome);
                        released += 1;
                    }
                    (None, None) | (Some(_), _) => assert_eq!(decision, TransferDecision::Ignore),
                }
                assert_eq!(
                    transfer.state(),
                    finished.map_or(TransferState::Proceeding, TransferState::Finished)
                );
            }
            assert_eq!(released, usize::from(finished.is_some()));
        }
    }
    Ok(())
}
