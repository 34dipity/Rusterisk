use super::{answer, engine, establish, first, invitation, originate, scoped, Dialog, PEER};
use rusterisk_config::Protocol;
use rusterisk_sip::{Engine, Retained, SipError, SipEvent, StreamFlowId};

fn occupy(
    engine: &mut Engine,
    protocol: Protocol,
    flow: StreamFlowId,
    name: &str,
) -> Result<Dialog, SipError> {
    let offer = invitation(protocol, "", 9, &format!("{name}-challenge"))?;
    engine.receive_on_flow(offer.as_bytes(), PEER, flow, 0)?;
    let dialog = establish(engine, protocol, flow, &format!("{name}-dialog"), 0)?;
    originate(engine, protocol, flow, &format!("{name}-outgoing"), 7, 3)?;
    let ending = format!("{name}-ending");
    let offered = originate(engine, protocol, flow, &ending, 7, 3)?;
    let accepted = answer(protocol, &first(&offered)?.bytes, &ending)?;
    engine.receive_on_flow(&accepted, PEER, flow, 3)?;
    scoped(&engine.cancel(&ending, 7, 3)?, flow);
    Ok(dialog)
}

fn doubled(single: Retained) -> Retained {
    Retained {
        transactions: single.transactions * 2,
        replies: single.replies * 2,
        outgoing: single.outgoing * 2,
        challenges: single.challenges * 2,
        incoming: single.incoming * 2,
        forks: single.forks * 2,
        refers: single.refers * 2,
        contacts: single.contacts * 2,
    }
}

#[test]
fn a_closed_flow_takes_its_own_calls_and_replies_with_it() -> Result<(), SipError> {
    for protocol in [Protocol::Tcp, Protocol::Tls] {
        let mut engine = engine(protocol)?;
        let open = StreamFlowId::new(901)?;
        let closed = StreamFlowId::new(902)?;
        let kept = occupy(&mut engine, protocol, open, "kept")?;
        let alone = engine.retained();
        assert!(alone.transactions > 0 && alone.replies > 0);
        assert!(alone.outgoing > 0 && alone.incoming > 0);
        let lost = occupy(&mut engine, protocol, closed, "lost")?;
        assert_eq!(engine.retained(), doubled(alone));
        let ended = engine.disconnected_flow(closed);
        assert!(ended.datagrams.is_empty());
        assert_eq!(engine.retained(), alone);
        for event in &ended.events {
            match event {
                SipEvent::IncomingEnded { id, .. } | SipEvent::Ended { id, .. } => {
                    assert!(*id == lost.id || id == "lost-outgoing", "{id}");
                }
                other => return Err(unexpected(other)),
            }
        }
        let replay = engine.receive_on_flow(kept.invitation.as_bytes(), PEER, open, 4)?;
        assert_eq!(first(&replay)?.bytes, kept.answer);
    }
    Ok(())
}

fn unexpected(_event: &SipEvent) -> SipError {
    SipError::InvalidPacket
}
