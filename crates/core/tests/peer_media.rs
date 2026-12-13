use rusterisk_core::{AudioGate, Call, CallEvent, CoreError, MuteDirection, PeerMediaDirection};

const DIRECTIONS: [(PeerMediaDirection, bool, bool); 4] = [
    (PeerMediaDirection::SendReceive, true, true),
    (PeerMediaDirection::SendOnly, true, false),
    (PeerMediaDirection::ReceiveOnly, false, true),
    (PeerMediaDirection::Inactive, false, false),
];

fn permissions(gate: AudioGate) -> (bool, bool) {
    match gate {
        AudioGate::Open => (true, true),
        AudioGate::IncomingMuted => (false, true),
        AudioGate::OutgoingMuted => (true, false),
        AudioGate::Closed => (false, false),
    }
}

#[test]
fn each_reoffer_respects_the_local_limit_in_the_peers_frame_of_reference() {
    for (offered, sends, receives) in DIRECTIONS {
        for (limit, may_send, may_receive) in DIRECTIONS {
            let agreed = offered.intersection(limit);
            assert_eq!(agreed.can_send(), sends && may_send);
            assert_eq!(agreed.can_receive(), receives && may_receive);
            assert!(offered.allows_answer(agreed.reciprocal()));
            assert_eq!(agreed, limit.intersection(offered));
        }
    }
}

#[test]
fn only_a_locally_restricted_answer_limits_future_peer_offers() {
    use PeerMediaDirection::{Inactive, ReceiveOnly, SendOnly, SendReceive};

    for (offer, _, _) in DIRECTIONS {
        for (answer, _, _) in DIRECTIONS {
            let expected = match (offer, answer) {
                (SendReceive, SendReceive)
                | (SendOnly, ReceiveOnly)
                | (ReceiveOnly, SendOnly)
                | (Inactive, Inactive) => Some(SendReceive),
                (SendReceive, SendOnly) => Some(ReceiveOnly),
                (SendReceive, ReceiveOnly) => Some(SendOnly),
                (SendReceive | SendOnly | ReceiveOnly, Inactive) => Some(Inactive),
                (SendOnly, SendOnly | SendReceive)
                | (ReceiveOnly, ReceiveOnly | SendReceive)
                | (Inactive, SendReceive | SendOnly | ReceiveOnly) => None,
            };
            assert_eq!(offer.peer_limit_after_local_answer(answer), expected);
        }
    }
}

#[test]
fn permitted_answers_include_every_restriction_of_the_reciprocal_direction() {
    use PeerMediaDirection::{Inactive, ReceiveOnly, SendOnly, SendReceive};

    // RFC 3264 section 6.1 gives the answerer's permitted choices for each offer.
    let choices: [(
        PeerMediaDirection,
        PeerMediaDirection,
        &[PeerMediaDirection],
    ); 4] = [
        (
            SendReceive,
            SendReceive,
            &[SendReceive, SendOnly, ReceiveOnly, Inactive],
        ),
        (SendOnly, ReceiveOnly, &[ReceiveOnly, Inactive]),
        (ReceiveOnly, SendOnly, &[SendOnly, Inactive]),
        (Inactive, Inactive, &[Inactive]),
    ];
    for (offer, full, allowed) in choices {
        assert_eq!(offer.reciprocal(), full);
        for (answer, _, _) in DIRECTIONS {
            assert_eq!(
                offer.allows_answer(answer),
                allowed.contains(&answer),
                "offer {offer:?} and answer {answer:?}"
            );
        }
    }
}

#[test]
fn peer_media_permissions_intersect_local_controls_without_replacing_them() -> Result<(), CoreError>
{
    let answered = Call::incoming(7).apply(CallEvent::Answer).call();
    for local in [
        None,
        Some(MuteDirection::Incoming),
        Some(MuteDirection::Outgoing),
        Some(MuteDirection::Both),
    ] {
        let call = match local {
            None => answered,
            Some(direction) => answered.mute(direction)?,
        };
        let (local_receive, local_send) = permissions(call.audio_gate());
        for (direction, peer_sends, peer_receives) in DIRECTIONS {
            let negotiated = call.with_peer_direction(direction)?;
            assert_eq!(negotiated.peer_direction(), direction);
            assert_eq!(direction.can_send(), peer_sends);
            assert_eq!(direction.can_receive(), peer_receives);
            assert_eq!(
                permissions(negotiated.audio_gate()),
                (local_receive && peer_sends, local_send && peer_receives)
            );
            assert_eq!(negotiated.with_peer_direction(direction)?, negotiated);
            assert_eq!(
                negotiated
                    .with_peer_direction(PeerMediaDirection::SendReceive)?
                    .audio_gate(),
                call.audio_gate()
            );
            let held = call.hold()?.with_peer_direction(direction)?;
            assert_eq!(held.audio_gate(), AudioGate::Closed);
            assert_eq!(held.resume()?.audio_gate(), negotiated.audio_gate());
            let restored = negotiated.unmute(MuteDirection::Both)?;
            assert_eq!(
                permissions(restored.audio_gate()),
                (peer_sends, peer_receives)
            );
        }
    }
    Ok(())
}

#[test]
fn media_direction_updates_cannot_activate_unanswered_or_terminal_calls() -> Result<(), CoreError> {
    let initial = Call::incoming(7);
    assert_eq!(initial.peer_direction(), PeerMediaDirection::SendReceive);
    for (direction, _, _) in DIRECTIONS {
        let pending = initial.with_peer_direction(direction)?;
        assert_eq!(pending.audio_gate(), AudioGate::Closed);
        for event in [CallEvent::Cancel, CallEvent::Hangup, CallEvent::Timeout] {
            let ended = pending.apply(event).call();
            assert_eq!(ended.audio_gate(), AudioGate::Closed);
            for (late, _, _) in DIRECTIONS {
                assert_eq!(ended.with_peer_direction(late), Err(CoreError::Ended));
                assert_eq!(
                    ended.apply(CallEvent::Answer).call().audio_gate(),
                    AudioGate::Closed
                );
            }
        }
    }
    Ok(())
}
