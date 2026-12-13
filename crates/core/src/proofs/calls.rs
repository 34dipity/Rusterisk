use super::arbitrary_call;
use crate::{
    AudioGate, Call, CallEvent, CallState, ConnectionClaim, MediaConnection, MediaState,
    PeerMediaDirection, Transition,
};

#[derive(Clone, Copy, kani::Arbitrary)]
enum Phase {
    Initial,
    Ringing,
    Early,
    Talking,
    Held,
    Ended,
}

fn valid_call() -> Call {
    let mut call = arbitrary_call();
    (call.state, call.media) = match kani::any::<Phase>() {
        Phase::Initial => (CallState::Down, MediaState::Waiting),
        Phase::Ringing => (CallState::Ringing, MediaState::Waiting),
        Phase::Early => (CallState::Ringing, MediaState::Early),
        Phase::Talking => (CallState::Up, MediaState::Active),
        Phase::Held => (CallState::Up, MediaState::Held),
        Phase::Ended => (CallState::Ended, MediaState::Released),
    };
    if call.state != CallState::Up {
        call.bridge = None;
    }
    if call.state == CallState::Ended {
        call.mute = AudioGate::Closed;
        call.connection = MediaConnection::Released;
        call.connection_claim = ConnectionClaim::Released;
    } else {
        call.connection = if kani::any() {
            MediaConnection::Connected
        } else {
            MediaConnection::Pending
        };
        call.connection_claim = if kani::any() {
            ConnectionClaim::Claimed
        } else {
            ConnectionClaim::Available
        };
    }
    call
}

pub(super) fn consistent(call: Call) -> bool {
    let live = call.state() != CallState::Ended;
    let phase = match call.state() {
        CallState::Down => call.media() == MediaState::Waiting,
        CallState::Ringing => matches!(call.media(), MediaState::Waiting | MediaState::Early),
        CallState::Up => matches!(call.media(), MediaState::Active | MediaState::Held),
        CallState::Ended => call.media() == MediaState::Released && call.mute == AudioGate::Closed,
    };
    phase
        && (call.bridge().is_none() || call.state() == CallState::Up)
        && (call.media_connection() != MediaConnection::Released) == live
        && (call.connection_claim() != ConnectionClaim::Released) == live
}

#[kani::proof]
#[kani::unwind(2)]
fn signaling_preserves_the_lifecycle_and_releases_once() {
    let prior = valid_call();
    let generation = prior.generation();
    let initial = Call::incoming(generation);
    assert_eq!(initial, Call::outgoing(generation));
    assert!(consistent(initial) && consistent(prior));
    assert_eq!(initial.state(), CallState::Down);
    assert_eq!(initial.media_connection(), MediaConnection::Pending);
    assert_eq!(initial.connection_claim(), ConnectionClaim::Available);
    assert_eq!(initial.peer_direction(), PeerMediaDirection::SendReceive);
    assert_eq!(initial.mute, AudioGate::Open);

    let event = kani::any::<CallEvent>();
    let decision = prior.apply(event);
    let next = decision.call();
    assert!(consistent(next));
    assert_eq!(next.generation(), generation);
    assert_eq!(next.peer_direction(), prior.peer_direction());
    let action = match event {
        CallEvent::Ring if prior.state() == CallState::Down => Transition::Notify,
        CallEvent::Answer if matches!(prior.state(), CallState::Down | CallState::Ringing) => {
            Transition::Connect
        }
        CallEvent::Cancel | CallEvent::Hangup | CallEvent::Timeout
            if prior.state() != CallState::Ended =>
        {
            Transition::Release
        }
        CallEvent::Ring
        | CallEvent::Answer
        | CallEvent::Cancel
        | CallEvent::Hangup
        | CallEvent::Timeout => Transition::Ignore,
    };
    assert_eq!(decision.transition(), action);
    match action {
        Transition::Ignore => assert_eq!(next, prior),
        Transition::Notify => assert_eq!(
            next,
            Call {
                state: CallState::Ringing,
                ..prior
            }
        ),
        Transition::Connect => assert_eq!(
            next,
            Call {
                state: CallState::Up,
                media: MediaState::Active,
                ..prior
            }
        ),
        Transition::Release => {
            assert_eq!(next.state(), CallState::Ended);
            assert_eq!(next.apply(kani::any()).transition(), Transition::Ignore);
        }
    }
    kani::cover!(action == Transition::Notify);
    kani::cover!(prior.media() == MediaState::Early && action == Transition::Connect);
    kani::cover!(prior.state() == CallState::Down && action == Transition::Connect);
    kani::cover!(
        prior.media() == MediaState::Held
            && action == Transition::Release
            && prior.bridge().is_some()
    );
    kani::cover!(prior.state() == CallState::Ended && event == CallEvent::Answer);
    kani::cover!(prior.media() == MediaState::Held && event == CallEvent::Answer);
}

#[kani::proof]
#[kani::unwind(2)]
fn hold_and_resume_retain_media_permissions() {
    use crate::CoreError;
    let call = valid_call();
    let held = call.hold();
    let resumed = call.resume();
    if call.state() == CallState::Ended {
        assert_eq!(held, Err(CoreError::Ended));
        assert_eq!(resumed, Err(CoreError::Ended));
    } else {
        if call.state() == CallState::Up {
            let waiting = Call {
                media: MediaState::Held,
                ..call
            };
            assert!(held == Ok(waiting));
            assert_eq!(waiting.audio_gate(), AudioGate::Closed);
            assert!(waiting.generated_audio_gate() == call.generated_audio_gate());
            assert_eq!(waiting.hold(), held);
            assert_eq!(
                waiting.resume(),
                Ok(Call {
                    media: MediaState::Active,
                    ..call
                })
            );
        } else {
            assert_eq!(held, Err(CoreError::NotAnswered));
        }
        if call.media() == MediaState::Held {
            assert_eq!(
                resumed,
                Ok(Call {
                    media: MediaState::Active,
                    ..call
                })
            );
        } else {
            assert_eq!(resumed, Err(CoreError::NotHeld));
        }
    }
    kani::cover!(call.media() == MediaState::Active && call.audio_gate() == AudioGate::Open);
    kani::cover!(call.media() == MediaState::Held && call.mute == AudioGate::OutgoingMuted);
    kani::cover!(call.media() == MediaState::Early && held.is_err());
    kani::cover!(call.state() == CallState::Ended && resumed.is_err());
}

#[kani::proof]
#[kani::unwind(3)]
fn audio_control_changes_only_the_requested_directions() {
    use super::audio::permissions;
    use crate::{CoreError, MuteDirection};
    let call = valid_call();
    let direction = kani::any::<MuteDirection>();
    let peer = kani::any::<super::SymbolicPeerDirection>().value();
    let muted = call.mute(direction);
    let unmuted = call.unmute(direction);
    let negotiated = call.with_peer_direction(peer);
    if call.state() == CallState::Ended {
        assert_eq!(muted, Err(CoreError::Ended));
        assert_eq!(unmuted, Err(CoreError::Ended));
        assert_eq!(negotiated, Err(CoreError::Ended));
    } else {
        let (incoming, outgoing) = permissions(call.mute);
        let receive = direction != MuteDirection::Outgoing;
        let send = direction != MuteDirection::Incoming;
        assert_eq!(
            negotiated,
            Ok(Call {
                peer_direction: peer,
                ..call
            })
        );
        for (result, expected) in [
            (muted, (incoming && !receive, outgoing && !send)),
            (unmuted, (incoming || receive, outgoing || send)),
        ] {
            let Ok(changed) = result else {
                assert!(false, "live audio control failed");
                return;
            };
            assert_eq!(permissions(changed.mute), expected);
            assert_eq!(
                Call {
                    mute: call.mute,
                    ..changed
                },
                call
            );
            assert!(consistent(changed));
        }
    }
    kani::cover!(call.media() == MediaState::Held && peer == PeerMediaDirection::Inactive);
    kani::cover!(call.media() == MediaState::Early && direction == MuteDirection::Incoming);
    kani::cover!(call.mute == AudioGate::IncomingMuted && direction == MuteDirection::Outgoing);
    kani::cover!(call.state() == CallState::Ended && direction == MuteDirection::Both);
}

#[kani::proof]
#[kani::unwind(2)]
fn a_media_notification_cannot_claim_or_answer_a_call() {
    use crate::CoreError;
    let call = valid_call();
    let connection = call.connect_media();
    let claimed = call.claim_connection();
    let early = call.admit_early_media();
    let pending = call.media_connection() == MediaConnection::Pending;
    assert_eq!(
        connection.transition(),
        if pending {
            Transition::Notify
        } else {
            Transition::Ignore
        }
    );
    assert_eq!(
        connection.call(),
        if pending {
            Call {
                connection: MediaConnection::Connected,
                ..call
            }
        } else {
            call
        }
    );
    assert!(consistent(connection.call()));
    assert_eq!(
        connection.call().connect_media().transition(),
        Transition::Ignore
    );
    match call.connection_claim() {
        ConnectionClaim::Available => {
            assert_eq!(
                claimed,
                Ok(Call {
                    connection_claim: ConnectionClaim::Claimed,
                    ..call
                })
            );
            assert_eq!(
                claimed.and_then(Call::claim_connection),
                Err(CoreError::ConnectionClaimed)
            );
        }
        ConnectionClaim::Claimed => assert_eq!(claimed, Err(CoreError::ConnectionClaimed)),
        ConnectionClaim::Released => assert_eq!(claimed, Err(CoreError::Ended)),
    }
    match call.state() {
        CallState::Ringing => assert_eq!(
            early,
            Ok(Call {
                media: MediaState::Early,
                ..call
            })
        ),
        CallState::Down | CallState::Up => assert_eq!(early, Err(CoreError::NotRinging)),
        CallState::Ended => assert_eq!(early, Err(CoreError::Ended)),
    }
    kani::cover!(pending && call.state() == CallState::Down);
    kani::cover!(pending && early.is_ok());
    kani::cover!(!pending && call.media() == MediaState::Held && claimed.is_ok());
    kani::cover!(call.state() == CallState::Ended);
}

#[kani::proof]
#[kani::unwind(2)]
fn only_the_current_bridge_can_detach_a_live_call() {
    use crate::CoreError;
    let call = valid_call();
    let bridge: u64 = kani::any();
    let joined = call.join(bridge);
    let left = call.leave(bridge);
    match call.state() {
        CallState::Ended => assert_eq!(joined, Err(CoreError::Ended)),
        CallState::Down | CallState::Ringing => assert_eq!(joined, Err(CoreError::NotAnswered)),
        CallState::Up if call.bridge().is_some() => {
            assert_eq!(joined, Err(CoreError::AlreadyBridged))
        }
        CallState::Up => {
            assert_eq!(
                joined,
                Ok(Call {
                    bridge: Some(bridge),
                    ..call
                })
            );
            assert_eq!(joined.and_then(|member| member.leave(bridge)), Ok(call));
        }
    }
    if call.bridge() == Some(bridge) {
        assert_eq!(
            left,
            Ok(Call {
                bridge: None,
                ..call
            })
        );
        assert!(left.and_then(|member| member.join(bridge)) == Ok(call));
    } else {
        assert!(left == Err(CoreError::WrongBridge));
    }
    kani::cover!(call.media() == MediaState::Held && left.is_ok());
    kani::cover!(call.media() == MediaState::Active && bridge == u64::MAX && joined.is_ok());
    kani::cover!(call.bridge().is_some() && left.is_err() && joined.is_err());
    kani::cover!(call.media() == MediaState::Early && joined.is_err());
}

#[kani::proof]
#[kani::unwind(2)]
fn connected_media_requires_two_live_phones_on_the_requested_bridge() {
    let left = valid_call();
    let right = valid_call();
    let bridge: u64 = kani::any();
    let ready = |call: Call| {
        matches!(call.media(), MediaState::Active | MediaState::Held)
            && call.media_connection() == MediaConnection::Connected
    };
    let both = ready(left) && ready(right);
    let members = left.bridge() == Some(bridge) && right.bridge() == Some(bridge);
    let distinct = left.generation() != right.generation();
    let connected = left.shares_connected_bridge(right, bridge);
    assert!(connected == (both && members && distinct));
    assert!(connected == right.shares_connected_bridge(left, bridge));

    kani::cover!(members && both && !distinct);
    kani::cover!(members && distinct && ready(left) && !ready(right));
    kani::cover!(both && distinct && left.bridge() == Some(bridge) && right.bridge().is_none());
    kani::cover!(
        both && distinct && left.bridge() == right.bridge() && left.bridge().is_some() && !members
    );
    kani::cover!(
        left.media() == MediaState::Early
            && left.media_connection() == MediaConnection::Connected
            && ready(right)
    );
    kani::cover!(left.state() == CallState::Ended && ready(right));
    if !connected {
        return;
    }
    kani::cover!(bridge == 0 && left.generation() > right.generation());
    kani::cover!(
        bridge == u64::MAX
            && left.media() == MediaState::Held
            && right.media() == MediaState::Active
    );
    let replacement: u64 = kani::any();
    let move_to = |phone: Call| phone.leave(bridge).and_then(|call| call.join(replacement));
    let (Ok(first), Ok(second)) = (move_to(left), move_to(right)) else {
        assert!(false, "both connected phones must be able to move");
        return;
    };
    assert!(first.shares_connected_bridge(right, bridge) == (replacement == bridge));
    assert!(first.shares_connected_bridge(second, bridge) == (replacement == bridge));
    assert!(first.shares_connected_bridge(second, replacement));
    let ended = first.apply(CallEvent::Hangup).call();
    assert!(!ended.shares_connected_bridge(second, replacement));
    kani::cover!(replacement == bridge);
    kani::cover!(replacement > bridge && right.media() == MediaState::Held);
}

#[kani::proof]
#[kani::unwind(2)]
fn app_handoffs_preserve_the_first_channel_and_media_setting() {
    use crate::{CallBinding, CallHandle, RecordingSession};

    let origin: (u64, u64) = kani::any();
    let active: (u64, u64) = kani::any();
    let previous: (u64, u64) = kani::any();
    let target: (u64, u64) = kani::any();
    let rollback: bool = kani::any();
    let start: bool = kani::any();
    let phone: bool = kani::any();
    let app: bool = kani::any();
    let recipient = CallHandle::new(origin.1);
    let mut call = CallBinding::new(recipient, origin, start);
    assert!(call.initial() == recipient && *call.current() == origin);
    assert!(call.media_permitted(true, true) == start);
    let mut recording = RecordingSession::new(call.initial());
    if start {
        recording.admit();
    }

    call.handoff(&origin, &active);
    assert!(*call.current() == active);
    assert!(call.initial() == recipient);
    let matched = previous.0 == active.0 && previous.1 == active.1;
    call.handoff(&previous, &target);
    let expected = if matched { target } else { active };
    assert!(*call.current() == expected);
    assert!(call.initial() == recipient);
    let access = call.media_permitted(phone, app);
    assert!(access == (start && phone && app));

    if rollback {
        call.handoff(&target, &active);
    }
    assert!(*call.current() == if rollback { active } else { expected });
    assert!(call.initial() == recipient);
    assert!(call.media_permitted(true, true) == start);
    assert!(call.media_permitted(phone, app) == access);
    recording.release();
    assert!(recording.finish() == start.then_some(call.initial()));

    kani::cover!(!start && !phone && !app && !access);
    kani::cover!(!start && !phone && app && !access);
    kani::cover!(!start && phone && !app && !access);
    kani::cover!(!start && phone && app && !access && matched && target != active);
    kani::cover!(start && !phone && !app && !access);
    kani::cover!(start && !phone && app && !access);
    kani::cover!(start && phone && !app && !access);
    kani::cover!(start && phone && app && access && matched && target != active);
    kani::cover!(matched && rollback && target != active && active != origin);
    kani::cover!(matched && !rollback && target != active && target != origin);
    kani::cover!(previous.0 == active.0 && previous.1 != active.1 && target != active);
    kani::cover!(previous.0 != active.0 && previous.1 == active.1 && target != active);
    kani::cover!(previous == origin && !matched && target != active);
    kani::cover!(
        matched
            && origin.0 == target.0
            && origin.1 != target.1
            && recipient.slot() == CallHandle::new(target.1).slot()
            && !rollback
    );
}

#[kani::proof]
#[kani::unwind(2)]
fn every_call_operation_preserves_the_lifecycle_invariant() {
    use crate::CoreError;
    let current = arbitrary_call();
    let id = current.generation();
    assert!(consistent(Call::incoming(id)) && consistent(Call::outgoing(id)));
    if !consistent(current) {
        return;
    }

    let live = current.state() != CallState::Ended;
    let answered = current.state() == CallState::Up;
    let preserves = |next: Call| {
        let forward = match current.state() {
            CallState::Down => true,
            CallState::Ringing => next.state() != CallState::Down,
            CallState::Up => matches!(next.state(), CallState::Up | CallState::Ended),
            CallState::Ended => next == current,
        };
        let no_reclaim = current.connection_claim() != ConnectionClaim::Claimed
            || next.connection_claim() != ConnectionClaim::Available;
        let no_reconnect = current.media_connection() != MediaConnection::Connected
            || next.media_connection() != MediaConnection::Pending;
        consistent(next) && next.generation() == id && forward && no_reclaim && no_reconnect
    };
    let control = |result: Result<Call, CoreError>, allowed: bool| match result {
        Ok(next) => allowed && next.state() == current.state() && preserves(next),
        Err(_) => !allowed,
    };
    let event: CallEvent = kani::any();
    let signal = current.apply(event);
    let media = current.connect_media();
    assert!(preserves(signal.call()));
    assert!(
        (signal.transition() == Transition::Release)
            == (live && signal.state() == CallState::Ended)
    );
    assert!(preserves(media.call()) && media.state() == current.state());
    let claim = current.claim_connection();
    assert!(control(
        claim,
        current.connection_claim() == ConnectionClaim::Available
    ));
    let early = current.admit_early_media();
    assert!(control(early, current.state() == CallState::Ringing));
    let direction = kani::any::<super::SymbolicPeerDirection>().value();
    assert!(control(current.with_peer_direction(direction), live));
    let mute = kani::any();
    assert!(control(current.mute(mute), live));
    assert!(control(current.unmute(mute), live));
    assert!(control(current.hold(), answered));
    assert!(control(
        current.resume(),
        current.media() == MediaState::Held
    ));
    let bridge: u64 = kani::any();
    let join = current.join(bridge);
    let leave = current.leave(bridge);
    assert!(control(join, answered && current.bridge().is_none()));
    assert!(control(leave, current.bridge() == Some(bridge)));

    kani::cover!(current.state() == CallState::Down && signal.state() == CallState::Ringing);
    kani::cover!(current.state() == CallState::Down && signal.state() == CallState::Up);
    kani::cover!(current.media() == MediaState::Waiting && early.is_ok());
    kani::cover!(current.media() == MediaState::Early && signal.state() == CallState::Up);
    kani::cover!(current.media() == MediaState::Active && join.is_ok() && bridge == u64::MAX);
    kani::cover!(current.media() == MediaState::Held && leave.is_ok() && bridge == 0);
    kani::cover!(answered && current.bridge().is_some() && leave.is_err());
    kani::cover!(claim.is_ok() && current.media_connection() == MediaConnection::Connected);
    kani::cover!(
        current.connection_claim() == ConnectionClaim::Claimed
            && media.transition() == Transition::Notify
    );
    kani::cover!(
        current.media() == MediaState::Held
            && current.connection_claim() == ConnectionClaim::Claimed
    );
    kani::cover!(current.media() == MediaState::Held && signal.transition() == Transition::Release);
    kani::cover!(current.state() == CallState::Ended && event == CallEvent::Answer);
    kani::cover!(
        answered
            && direction == PeerMediaDirection::Inactive
            && mute == crate::MuteDirection::Incoming
    );
    kani::cover!(id == u64::MAX && !live && signal.transition() == Transition::Ignore);
}

#[kani::proof]
#[kani::unwind(2)]
fn only_a_first_alert_rings_and_cancellation_waits_for_progress() {
    use crate::{InviteAction, InviteInput, InviteProgress};
    use InviteProgress::{Calling, CancelPending, Cancelling, Proceeding, Ringing};

    let before = match kani::any::<u8>() {
        0 => Calling,
        1 => Proceeding,
        2 => Ringing,
        3 => CancelPending,
        _ => Cancelling {
            expires: kani::any(),
        },
    };
    let cancel = kani::any::<bool>();
    let code = kani::any::<u16>();
    let now = kani::any::<u64>();
    let input = if cancel {
        InviteInput::Cancel
    } else {
        InviteInput::Provisional(code)
    };
    let (after, action) = before.update(input, now);
    let provisional = !cancel && code >= 100 && code < 200;
    let alerted = !cancel && code == 180 && matches!(before, Calling | Proceeding);
    let sent = (cancel && matches!(before, Proceeding | Ringing))
        || (provisional && before == CancelPending);
    assert!(!after.is_cancelled() || action != InviteAction::Ring);

    assert_eq!(action == InviteAction::Ring, alerted);
    assert_eq!(action == InviteAction::Cancel, sent);
    assert_eq!(action == InviteAction::Wait, !alerted && !sent);
    assert_eq!(
        before.is_cancelled(),
        matches!(before, CancelPending | Cancelling { .. })
    );
    assert_eq!(after.is_cancelled(), before.is_cancelled() || cancel);
    if sent {
        let end = if u64::MAX - now < 32_000 {
            u64::MAX
        } else {
            now + 32_000
        };
        assert_eq!(after, Cancelling { expires: end });
    } else if cancel && before == Calling {
        assert_eq!(after, CancelPending);
    } else if provisional && matches!(before, Calling | Proceeding) {
        assert_eq!(after, if alerted { Ringing } else { Proceeding });
    } else {
        assert_eq!(after, before);
    }
    let (repeated, second) = after.update(input, kani::any());
    assert_eq!(repeated, after);
    assert_eq!(second, InviteAction::Wait);

    kani::cover!(before == Calling && alerted);
    kani::cover!(before == Proceeding && alerted);
    kani::cover!(before == Ringing && provisional && code == 180);
    kani::cover!(before == Calling && provisional && code == 100);
    kani::cover!(before == Calling && provisional && code == 183);
    kani::cover!(before == Calling && cancel);
    kani::cover!(before == Proceeding && sent);
    kani::cover!(before == Ringing && sent);
    kani::cover!(before == CancelPending && sent && code == 180);
    kani::cover!(before == CancelPending && sent && code == 100);
    kani::cover!(before == CancelPending && cancel);
    kani::cover!(matches!(before, Cancelling { .. }) && provisional);
    kani::cover!(matches!(before, Cancelling { .. }) && cancel);
    kani::cover!(before == CancelPending && !cancel && code == 200);
    kani::cover!(sent && now == u64::MAX - 32_000);
    kani::cover!(sent && now > u64::MAX - 32_000);
}
