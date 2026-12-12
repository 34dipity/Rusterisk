use super::attended_arbitrary_call;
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
    let call = attended_arbitrary_call();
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
    assert_eq!(
        permissions(call.audio_gate()),
        if speech { allowed } else { closed }
    );
    assert_eq!(
        permissions(call.generated_audio_gate()),
        if generated { allowed } else { closed }
    );

    kani::cover!(speech && incoming && !outgoing && peer_sends && !peer_receives);
    kani::cover!(speech && !incoming && outgoing && !peer_sends && peer_receives);
    kani::cover!(speech && incoming && !outgoing && !peer_sends && peer_receives);
    kani::cover!(call.media() == MediaState::Held && allowed == (true, true));
    kani::cover!(call.media() == MediaState::Early && allowed == (true, true));
    kani::cover!(call.media() == MediaState::Released && allowed == (true, true));
}
