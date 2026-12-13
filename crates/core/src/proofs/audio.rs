use super::arbitrary_call;
use crate::{AudioGate, MediaState, PeerMediaDirection};

pub(super) fn permissions(gate: AudioGate) -> (bool, bool) {
    match gate {
        AudioGate::Open => (true, true),
        AudioGate::IncomingMuted => (false, true),
        AudioGate::OutgoingMuted => (true, false),
        AudioGate::Closed => (false, false),
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn media_never_bypasses_local_or_peer_restrictions() {
    let call = arbitrary_call();
    let (incoming, outgoing) = permissions(call.mute);
    let direction = call.peer_direction();
    let peer_sends = matches!(
        direction,
        PeerMediaDirection::SendReceive | PeerMediaDirection::SendOnly
    );
    let peer_receives = matches!(
        direction,
        PeerMediaDirection::SendReceive | PeerMediaDirection::ReceiveOnly
    );
    assert_eq!(direction.can_send(), peer_sends);
    assert_eq!(direction.can_receive(), peer_receives);
    let allowed = (incoming && peer_sends, outgoing && peer_receives);
    let closed = (false, false);
    let speech = call.media() == MediaState::Active;
    let generated = speech || matches!(call.media(), MediaState::Early | MediaState::Held);
    assert!(permissions(call.audio_gate()) == if speech { allowed } else { closed });
    assert!(permissions(call.generated_audio_gate()) == if generated { allowed } else { closed });

    kani::cover!(speech && incoming && !outgoing && peer_sends && !peer_receives);
    kani::cover!(speech && !incoming && outgoing && !peer_sends && peer_receives);
    kani::cover!(speech && incoming && !outgoing && !peer_sends && peer_receives);
    kani::cover!(call.media() == MediaState::Held && allowed == (true, true));
    kani::cover!(call.media() == MediaState::Early && allowed == (true, true));
    kani::cover!(call.media() == MediaState::Released && allowed == (true, true));
}

#[kani::proof]
#[kani::unwind(2)]
fn answers_obey_the_unicast_direction_rules_and_local_mute() {
    use PeerMediaDirection::{Inactive, ReceiveOnly, SendOnly, SendReceive};

    let offer = kani::any::<super::SymbolicPeerDirection>().value();
    let answer = kani::any::<super::SymbolicPeerDirection>().value();
    let local = arbitrary_call().mute;
    // RFC 3264 section 6.1 lists the answerer's choices for a unicast stream.
    let permitted = match offer {
        SendReceive => true,
        SendOnly => matches!(answer, ReceiveOnly | Inactive),
        ReceiveOnly => matches!(answer, SendOnly | Inactive),
        Inactive => answer == Inactive,
    };
    assert!(offer.allows_answer(answer) == permitted);
    // With the roles reversed, the original offer becomes the answer.
    let reversed = match answer {
        SendReceive => true,
        SendOnly => matches!(offer, ReceiveOnly | Inactive),
        ReceiveOnly => matches!(offer, SendOnly | Inactive),
        Inactive => offer == Inactive,
    };
    assert!(answer.allows_answer(offer) == reversed);
    let full = offer.reciprocal();
    assert!((permitted && reversed) == (answer == full));
    assert!(offer.allows_answer(full));
    assert_eq!(full.reciprocal(), offer);
    assert_eq!(full.can_send(), offer.can_receive());
    assert_eq!(full.can_receive(), offer.can_send());
    if permitted {
        let (receive, send) = permissions(local);
        let negotiated = answer.reciprocal().restrict(local);
        let incoming = receive && matches!(answer, SendReceive | ReceiveOnly);
        let outgoing = send && matches!(answer, SendReceive | SendOnly);
        assert_eq!(permissions(negotiated), (incoming, outgoing));
        assert_eq!(offer.restrict(negotiated), negotiated);
        assert_eq!(
            answer.restrict(full.restrict(local)),
            answer.restrict(local)
        );
    }

    kani::cover!(offer == SendReceive && answer == SendReceive);
    kani::cover!(offer == SendReceive && answer == SendOnly);
    kani::cover!(offer == SendReceive && answer == ReceiveOnly);
    kani::cover!(offer == SendReceive && answer == Inactive && permitted && !reversed);
    kani::cover!(offer == SendOnly && answer == SendReceive);
    kani::cover!(offer == SendOnly && answer == SendOnly);
    kani::cover!(offer == SendOnly && answer == ReceiveOnly);
    kani::cover!(offer == SendOnly && answer == Inactive);
    kani::cover!(offer == ReceiveOnly && answer == SendReceive);
    kani::cover!(offer == ReceiveOnly && answer == SendOnly);
    kani::cover!(offer == ReceiveOnly && answer == ReceiveOnly);
    kani::cover!(offer == ReceiveOnly && answer == Inactive);
    kani::cover!(offer == Inactive && answer == SendReceive && !permitted && reversed);
    kani::cover!(offer == Inactive && answer == SendOnly);
    kani::cover!(offer == Inactive && answer == ReceiveOnly);
    kani::cover!(offer == Inactive && answer == Inactive);
}

#[kani::proof]
#[kani::unwind(2)]
fn peer_reoffers_preserve_local_limits_and_allow_resume() {
    use PeerMediaDirection::{Inactive, ReceiveOnly, SendOnly, SendReceive};

    let first = kani::any::<super::SymbolicPeerDirection>().value();
    let answer = kani::any::<super::SymbolicPeerDirection>().value();
    let offer = kani::any::<super::SymbolicPeerDirection>().value();
    let limit = first.peer_limit_after_local_answer(answer);
    assert_eq!(limit.is_some(), first.allows_answer(answer));
    kani::cover!(first == SendOnly && limit.is_none());
    kani::cover!(first == ReceiveOnly && limit.is_none());
    kani::cover!(first == Inactive && limit.is_none());
    let Some(limit) = limit else { return };
    let initial = first.intersection(limit);
    assert_eq!(initial, answer.reciprocal());
    assert_eq!(initial.intersection(limit), initial);
    let negotiated = offer.intersection(limit);
    assert!(offer.allows_answer(negotiated.reciprocal()));
    let local = arbitrary_call().mute;
    assert_eq!(
        negotiated.restrict(local),
        limit.restrict(offer.restrict(local))
    );
    assert_eq!(negotiated, limit.intersection(offer));
    if first == initial {
        assert_eq!(negotiated, offer);
    } else {
        assert_eq!(
            negotiated.can_send(),
            offer.can_send() && answer.can_receive()
        );
        assert_eq!(
            negotiated.can_receive(),
            offer.can_receive() && answer.can_send()
        );
    }

    kani::cover!(first == Inactive && negotiated == SendReceive);
    kani::cover!(first == SendOnly && negotiated == SendReceive);
    kani::cover!(first == ReceiveOnly && negotiated == SendReceive);
    kani::cover!(first == SendReceive && answer == SendReceive && negotiated == Inactive);
    kani::cover!(first == SendReceive && answer == SendOnly && negotiated == ReceiveOnly);
    kani::cover!(first == SendReceive && answer == ReceiveOnly && negotiated == SendOnly);
    kani::cover!(first == SendReceive && answer == Inactive && offer == SendReceive);
    kani::cover!(first == SendOnly && answer == Inactive && offer == SendReceive);
    kani::cover!(first == ReceiveOnly && answer == Inactive && offer == SendReceive);
}
