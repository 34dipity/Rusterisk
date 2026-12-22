use super::{arbitrary_call, calls::consistent, SymbolicPeerDirection};
use crate::{
    AudioGate, Call, CallState, ConnectionClaim, MediaConnection, MediaState, PeerMediaDirection,
    Transfer, TransferOutcome, TransferState, TransferToken,
};

fn talking(bridge: u64) -> Call {
    Call {
        state: CallState::Up,
        media: MediaState::Active,
        connection: MediaConnection::Connected,
        connection_claim: ConnectionClaim::Claimed,
        bridge: Some(bridge),
        ..arbitrary_call()
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn failed_transfers_keep_audio_controls_through_resume() {
    let previous: u64 = kani::any();
    let fresh = previous ^ kani::any::<u64>().max(1);
    let original = talking(previous);
    let other = Call {
        generation: original.generation() ^ kani::any::<u64>().max(1),
        ..talking(previous)
    };
    let Ok(held) = original.hold() else {
        assert!(false, "an answered phone must accept hold");
        return;
    };
    let initiator: bool = kani::any();
    let (left, right) = if initiator {
        (held, other)
    } else {
        (other, held)
    };
    let token = TransferToken::new(kani::any());
    let Ok(mut start) = Transfer::begin(token, left, right) else {
        assert!(false, "both phones are on the original bridge");
        return;
    };
    assert!(start.release_bridge == previous);
    assert!(
        start.transferor
            == Call {
                bridge: None,
                ..left
            }
    );
    assert!(
        start.transferee
            == Call {
                bridge: None,
                ..right
            }
    );

    let (waiting, partner) = if initiator {
        (&mut start.transferor, start.transferee)
    } else {
        (&mut start.transferee, start.transferor)
    };
    let direction = kani::any::<SymbolicPeerDirection>().value();
    let Ok(updated) = waiting.with_peer_direction(direction) else {
        assert!(false, "the held phone can still negotiate media");
        return;
    };
    *waiting = updated;
    assert!(waiting.audio_gate() == AudioGate::Closed);
    assert!(!waiting.shares_connected_bridge(partner, previous));

    let Some((a, b)) = start
        .transfer
        .recover(token, fresh, start.transferor, start.transferee)
    else {
        assert!(false, "both original calls must recover");
        return;
    };
    let (restored, peer) = if initiator { (a, b) } else { (b, a) };
    let expected = Call {
        bridge: Some(fresh),
        peer_direction: direction,
        ..original
    };
    assert!(start.transfer.state() == TransferState::Finished(TransferOutcome::Failed));
    assert!(
        peer == Call {
            bridge: Some(fresh),
            ..other
        }
    );
    assert!(
        restored
            == Call {
                media: MediaState::Held,
                ..expected
            }
    );
    assert!(restored.audio_gate() == AudioGate::Closed);
    assert!(restored.generated_audio_gate() == expected.generated_audio_gate());
    assert!(restored.resume() == Ok(expected));
    assert!(consistent(expected) && consistent(peer));
    assert!(expected.shares_connected_bridge(peer, fresh));
    assert!(!expected.shares_connected_bridge(peer, previous));

    kani::cover!(initiator && original.peer_direction() == PeerMediaDirection::SendOnly);
    kani::cover!(!initiator && other.peer_direction() == PeerMediaDirection::ReceiveOnly);
    kani::cover!(
        original.peer_direction() == PeerMediaDirection::Inactive
            && expected.audio_gate() == AudioGate::Open
    );
    kani::cover!(
        original.audio_gate() == AudioGate::Open && direction == PeerMediaDirection::Inactive
    );
    kani::cover!(
        original.mute == AudioGate::IncomingMuted
            && expected.audio_gate() == AudioGate::IncomingMuted
    );
    kani::cover!(
        original.mute == AudioGate::OutgoingMuted
            && expected.audio_gate() == AudioGate::OutgoingMuted
    );
    kani::cover!(
        original.mute == AudioGate::OutgoingMuted && direction == PeerMediaDirection::ReceiveOnly
    );
    kani::cover!(
        original.mute == AudioGate::IncomingMuted && direction == PeerMediaDirection::SendOnly
    );
    kani::cover!(peer.mute == AudioGate::Closed && expected.audio_gate() == AudioGate::Open);
    kani::cover!(fresh == u64::MAX && previous == 0 && original.generation() > other.generation());
}

#[kani::proof]
#[kani::unwind(2)]
fn a_transfer_requires_the_same_answered_pair_as_the_bridge() {
    use crate::{CallPairError, OwnedCallPair, TransferError};
    let left = arbitrary_call();
    let right = arbitrary_call();
    let same = left.generation() == right.generation();
    let answered = left.state() == CallState::Up && right.state() == CallState::Up;
    let shared = left.bridge().is_some() && left.bridge() == right.bridge();
    let pair = OwnedCallPair::new(left, right);
    let transfer = Transfer::begin(TransferToken::new(kani::any()), left, right);
    if same {
        assert!(pair == Err(CallPairError::Participants));
        assert!(transfer == Err(TransferError::Participants));
    } else if !answered {
        assert!(pair == Err(CallPairError::NotAnswered));
        assert!(transfer == Err(TransferError::NotAnswered));
    } else if !shared {
        assert!(pair == Err(CallPairError::Bridge));
        assert!(transfer == Err(TransferError::Bridge));
    } else {
        let (Ok(owned), Ok(start)) = (pair, transfer) else {
            assert!(false, "two distinct answered calls share one bridge");
            return;
        };
        assert!(Some(owned.bridge()) == left.bridge());
        assert!(start.release_bridge == owned.bridge());
        let [transferor, transferee] = owned.generations();
        assert!(transferor == left.generation());
        assert!(transferee == right.generation());
        assert!(
            start.transferor
                == Call {
                    bridge: None,
                    ..left
                }
        );
        assert!(
            start.transferee
                == Call {
                    bridge: None,
                    ..right
                }
        );
    }
    kani::cover!(same && !answered && !shared);
    kani::cover!(same && answered && shared);
    kani::cover!(!same && left.state() == CallState::Ringing && right.state() == CallState::Up);
    kani::cover!(!same && left.state() == CallState::Up && right.state() == CallState::Ended);
    kani::cover!(!same && answered && left.bridge().is_none() && right.bridge().is_none());
    kani::cover!(!same && answered && left.bridge().is_some() && right.bridge().is_none());
    kani::cover!(!same && answered && left.bridge() == Some(0) && right.bridge() == Some(u64::MAX));
    kani::cover!(
        transfer.is_ok()
            && left.media() == MediaState::Held
            && consistent(left)
            && consistent(right)
    );
    kani::cover!(
        transfer.is_ok()
            && right.media() == MediaState::Held
            && left.generation() > right.generation()
            && consistent(left)
            && consistent(right)
    );
}

#[kani::proof]
#[kani::unwind(17)]
fn retired_legs_cannot_end_an_attended_handoff() {
    use crate::{
        CallPairDecision as Pair, CallPairState, TransferDecision as Decision, TransferError,
    };
    let ids: [u64; 4] = kani::any();
    let [source, caller, consultation, target] = ids;
    let duplicate = source == caller
        || source == consultation
        || source == target
        || caller == consultation
        || caller == target
        || consultation == target;
    let bridge = 3;
    let token = TransferToken::new(bridge);
    let result = super::attended_proof_start(ids, token);
    if duplicate {
        assert!(result == Err(TransferError::Participants));
        kani::cover!(source == target && caller != consultation);
        return;
    }
    let Ok(start) = result else {
        assert!(
            false,
            "four distinct participants must complete the handoff"
        );
        return;
    };
    let mut transfer = start.transfer;
    let mut pair = start.pair;
    let [former, second] = start.release_bridges;
    assert!(former == 1 && second == 2 && pair.bridge() == bridge);
    let caller_left: bool = kani::any();
    let (departing, peer) = if caller_left {
        (caller, start.target)
    } else {
        (target, start.transferee)
    };
    for retired in [source, consultation] {
        assert!(transfer.participant_ended(token, retired) == Decision::Ignore);
        assert!(pair.participant_ended(bridge, retired, Some(peer)) == Pair::Ignore);
    }
    assert!(pair.retire(second) == Pair::Ignore);
    assert!(pair.participant_ended(former, departing, Some(peer)) == Pair::Ignore);
    assert!(transfer == start.transfer && pair == start.pair);

    let succeeded: bool = kani::any();
    let complete = Decision::Finished {
        outcome: TransferOutcome::Succeeded,
        release: token,
    };
    if succeeded {
        assert!(transfer.finish(token, TransferOutcome::Succeeded) == complete);
    }
    let cancelled = Decision::Finished {
        outcome: TransferOutcome::Cancelled,
        release: token,
    };
    let notice = transfer.participant_ended(token, departing);
    assert!(
        notice
            == if succeeded {
                Decision::Ignore
            } else {
                cancelled
            }
    );
    assert!(transfer.finish(token, TransferOutcome::Succeeded) == Decision::Ignore);

    let missing: bool = kani::any();
    let moved = !missing && kani::any::<bool>();
    let current = if missing {
        None
    } else if moved {
        let Ok(rejoined) = peer.leave(bridge).and_then(|call| call.join(4)) else {
            assert!(false, "the surviving call can move to another bridge");
            return;
        };
        Some(rejoined)
    } else {
        Some(peer)
    };
    let expected = if missing || moved {
        Pair::ReleaseBridge { release: bridge }
    } else {
        Pair::EndPeer {
            peer: if caller_left { target } else { caller },
            release: bridge,
        }
    };
    assert!(pair.participant_ended(bridge, departing, current) == expected);
    assert!(pair.state() == CallPairState::Released);
    assert!(pair.participant_ended(bridge, peer.generation(), None) == Pair::Ignore);
    assert!(pair.retire(bridge) == Pair::Ignore);
    kani::cover!(caller_left && succeeded && current == Some(peer));
    kani::cover!(!caller_left && succeeded && current == Some(peer));
    kani::cover!(caller_left && !succeeded && current == Some(peer));
    kani::cover!(!caller_left && !succeeded && current == Some(peer));
    kani::cover!(moved && succeeded);
    kani::cover!(moved && !succeeded);
    kani::cover!(missing && succeeded);
    kani::cover!(missing && !succeeded);
    kani::cover!(caller == u64::MAX && target == 1 && caller_left && current == Some(peer));
}

#[kani::proof]
#[kani::unwind(2)]
fn transfer_admission_and_reports_distinguish_refusal_from_failure() {
    use crate::{
        TransferProgress as Event, TransferReply as Reply, TransferReport as Report,
        TransferSubscription as Subscription, TransferTracking as Tracking,
    };

    let event: Event<u16> = kani::any();
    let subscription: Subscription = kani::any();
    let tracking: Tracking = kani::any();
    let reply = event.reply(subscription);
    let report = event.report(tracking);

    let subscribed = subscription == Subscription::Notify;
    let rejected = matches!(event, Event::Rejected(_));
    let failed = matches!(event, Event::Failed(_));
    let trying = event == Event::Trying;
    let handoff = event == Event::HandedOff;
    let until_answer = tracking == Tracking::UntilAnswer;

    // RFC 3515 sections 2.4.2 and 2.4.4 separate admission from the target result.
    assert!(matches!(reply, Reply::Subscribe) == (subscribed && !rejected));
    assert!(matches!(reply, Reply::Wait) == (!subscribed && trying));
    assert!(matches!(reply, Reply::Refuse(_)) == (rejected || (!subscribed && failed)));
    assert!(matches!(reply, Reply::Accept) == (!subscribed && !trying && !rejected && !failed));

    assert!(matches!(report, Report::Unchanged) == (trying || (handoff && until_answer)));
    assert!(
        matches!(report, Report::Succeeded)
            == (event == Event::Answered || (handoff && !until_answer))
    );
    assert!(matches!(report, Report::Ringing) == (event == Event::Ringing));
    assert!(matches!(report, Report::Failed(_)) == (rejected || failed));
    if let Event::Rejected(reason) | Event::Failed(reason) = event {
        assert!(report == Report::Failed(reason));
        if reply != Reply::Subscribe {
            assert!(reply == Reply::Refuse(reason));
        }
    }

    kani::cover!(subscribed && rejected);
    kani::cover!(!subscribed && rejected);
    kani::cover!(subscribed && failed);
    kani::cover!(!subscribed && failed);
    kani::cover!(subscribed && trying);
    kani::cover!(!subscribed && trying);
    kani::cover!(subscribed && handoff && until_answer);
    kani::cover!(subscribed && handoff && !until_answer);
    kani::cover!(!subscribed && handoff && until_answer);
    kani::cover!(!subscribed && handoff && !until_answer);
    kani::cover!(subscribed && event == Event::Ringing);
    kani::cover!(!subscribed && event == Event::Ringing);
    kani::cover!(subscribed && event == Event::Answered);
    kani::cover!(!subscribed && event == Event::Answered);
}

#[kani::proof]
#[kani::unwind(2)]
fn a_refresh_preserves_known_progress_only_within_the_live_interval() {
    use crate::{TransferNotice, TransferProvisional, TransferReport, TransferSchedule, Wake};

    let start: u64 = kani::any();
    let seconds: u32 = kani::any();
    let lifetime = u64::from(seconds) * 1000;
    let schedule = TransferSchedule::start(start, seconds);
    assert!(schedule.is_some() == (seconds != 0 && lifetime <= u64::MAX - start));
    kani::cover!(seconds == 0 && schedule.is_none());
    kani::cover!(seconds != 0 && schedule.is_none());
    let Some(initial) = schedule else {
        return;
    };
    let expires = start + lifetime;
    assert!(initial.wake() == Wake::At(expires));
    assert!(initial.current() == TransferProvisional::Trying);
    let ringing: bool = kani::any();
    let prior = if ringing {
        let TransferNotice::Wait(queued) = initial.advance(start, TransferReport::<u16>::Ringing)
        else {
            assert!(false, "ringing must wait after the initial report");
            return;
        };
        queued
    } else {
        initial
    };
    let now = kani::any::<u64>().max(start);
    let requested: u32 = kani::any();
    let delta = u64::from(requested) * 1000;
    let renewed = prior.refresh(now, requested);
    let live = now - start < lifetime;
    assert!(prior.live(now) == live);
    assert!(renewed.is_some() == (live && requested > 0 && delta <= u64::MAX - now));
    kani::cover!(seconds == u32::MAX && live);
    kani::cover!(expires == u64::MAX && now == expires);
    kani::cover!(live && requested == 0);
    kani::cover!(live && delta > u64::MAX - now);
    kani::cover!(now == expires && requested > 0);
    kani::cover!(now > expires && requested > 0);
    let Some(next) = renewed else {
        return;
    };
    assert!(next.current() == prior.current());
    assert!((next.current() == TransferProvisional::Ringing) == ringing);
    assert!(next.wake() == Wake::At(now + delta));
    assert!(!next.live(now + delta));
    assert!(next.live(now + delta - 1));
    if ringing {
        let duplicate = next.advance(now + delta - 1, TransferReport::<u16>::Ringing);
        assert!(duplicate == TransferNotice::Wait(next));
    }
    kani::cover!(now == expires - 1 && ringing);
    kani::cover!(now == start && !ringing);
    kani::cover!(now + delta == u64::MAX);
    kani::cover!(now + delta < expires);
}

#[kani::proof]
#[kani::unwind(2)]
fn queued_ringing_yields_to_expiry_and_final_results() {
    use crate::{
        TransferNotice as Notice, TransferProvisional as Stage, TransferReport as Report,
        TransferSchedule, Wake,
    };

    let start: u64 = kani::any();
    let seconds: u32 = kani::any();
    let Some(initial) = TransferSchedule::start(start, seconds) else {
        return;
    };
    let expires = start + u64::from(seconds) * 1000;
    let due = start + 1000;
    let prior = kani::any::<u64>().max(start).min(expires - 1);
    let known: bool = kani::any();
    let sent = known && prior >= due;
    let queued = known && prior < due;
    let schedule = if known {
        match initial.advance(prior, Report::<u16>::Ringing) {
            Notice::Wait(schedule) => {
                assert!(queued);
                schedule
            }
            Notice::Ringing { next, remaining_ms } => {
                assert!(sent && remaining_ms == expires - prior);
                next
            }
            Notice::Succeeded | Notice::Failed(_) | Notice::Expired(_) => {
                assert!(false, "live ringing cannot close the subscription");
                return;
            }
        }
    } else {
        initial
    };
    let current = if known { Stage::Ringing } else { Stage::Trying };
    assert!(schedule.current() == current);
    assert!(schedule.wake() == Wake::At(if queued { due } else { expires }));

    let now = kani::any::<u64>().max(prior);
    let report: Report<u16> = kani::any();
    let outcome = schedule.advance(now, report);
    let ended = now >= expires;
    let provisional = matches!(report, Report::Unchanged | Report::Ringing);
    let pending = !sent && (queued || report == Report::Ringing);
    let announce = !ended && provisional && pending && now >= due;
    assert!(matches!(outcome, Notice::Ringing { .. }) == announce);
    assert!(matches!(outcome, Notice::Wait(_)) == (!ended && provisional && !announce));
    if ended {
        assert!(outcome == Notice::Expired(current));
    } else if let Report::Failed(reason) = report {
        assert!(outcome == Notice::Failed(reason));
    } else if report == Report::Succeeded {
        assert!(outcome == Notice::Succeeded);
    }
    match outcome {
        Notice::Ringing { next, remaining_ms } => {
            assert!(remaining_ms == expires - now && remaining_ms > 0);
            assert!(next.current() == Stage::Ringing && next.wake() == Wake::At(expires));
            let again = kani::any::<u64>().max(now).min(expires - 1);
            assert!(next.advance(again, Report::<u16>::Ringing) == Notice::Wait(next));
        }
        Notice::Wait(next) => {
            assert!((next.current() == Stage::Ringing) == (sent || pending));
            assert!(next.wake() == Wake::At(if pending { due } else { expires }));
        }
        Notice::Expired(_) | Notice::Failed(_) | Notice::Succeeded => {}
    }
    kani::cover!(queued && now == due && announce);
    kani::cover!(queued && now == due && ended);
    kani::cover!(queued && now == due - 1 && report == Report::Ringing);
    kani::cover!(queued && now > due && report == Report::Unchanged && announce);
    kani::cover!(queued && !ended && now >= due && report == Report::Succeeded);
    kani::cover!(queued && !ended && now >= due && matches!(report, Report::Failed(_)));
    kani::cover!(sent && !ended && report == Report::Ringing);
    kani::cover!(!known && announce && now == expires - 1);
    kani::cover!(!known && now == start && report == Report::Ringing);
    kani::cover!(!known && now == expires && report == Report::Ringing);
    kani::cover!(sent && now == expires && report == Report::Succeeded);
    kani::cover!(queued && now > expires && matches!(report, Report::Failed(_)));
    kani::cover!(expires == u64::MAX && announce);
    kani::cover!(seconds == u32::MAX && ended && sent);
}

#[kani::proof]
#[kani::unwind(2)]
fn a_pending_transfer_distinguishes_trying_from_the_final_reply_deadline() {
    use crate::{AdmissionStatus, TransferAdmission};

    let received: u64 = kani::any();
    let timer = TransferAdmission::start(received);
    assert!(TransferAdmission::TRANSACTION_MS == 32_000);
    assert!(timer.is_some() == (u64::MAX - received >= 31_500));
    kani::cover!(received == u64::MAX - 31_499 && timer.is_none());
    let Some(timer) = timer else {
        return;
    };
    let now: u64 = kani::any();
    let delay_ms = now.saturating_sub(received);
    let sent: bool = kani::any();
    let wake = timer.wake(sent);
    assert!(timer.wake(false) == received + 3500);
    assert!(timer.wake(true) == received + 31_500);
    assert!(wake - received < TransferAdmission::TRANSACTION_MS);
    let expected = match delay_ms {
        0..=3499 => AdmissionStatus::Waiting,
        3500..=31_499 => AdmissionStatus::Trying { delay_ms },
        31_500.. => AdmissionStatus::Expired,
    };
    assert!(timer.status(now) == expected);
    assert!(
        (wake <= now)
            == (expected == AdmissionStatus::Expired
                || (!sent && matches!(expected, AdmissionStatus::Trying { .. })))
    );
    kani::cover!(now < received);
    kani::cover!(now == received);
    kani::cover!(delay_ms == 3499 && !sent);
    kani::cover!(delay_ms == 3500 && !sent && now == wake);
    kani::cover!(delay_ms == 3500 && sent && now < wake);
    kani::cover!(delay_ms == 31_499 && sent);
    kani::cover!(delay_ms == 31_500 && sent && now == u64::MAX);
    kani::cover!(delay_ms == 31_500 && !sent);
    kani::cover!(delay_ms > 32_000);
}
