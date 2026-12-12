use super::attended_arbitrary_call;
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
    let mut call = attended_arbitrary_call();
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

fn consistent(call: Call) -> bool {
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
