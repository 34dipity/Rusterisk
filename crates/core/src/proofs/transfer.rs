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
