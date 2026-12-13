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
