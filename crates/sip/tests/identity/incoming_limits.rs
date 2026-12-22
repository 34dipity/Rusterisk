use super::{authenticated_invite, config, direction_offer, incoming_id};
use rsipstack::sip::SipMessage;
use rusterisk_sip::{Engine, RejectReason, SipError};

#[test]
fn an_answer_needs_a_nonzero_generation() -> Result<(), SipError> {
    let mut engine = Engine::new(config()?, [7; 32]);
    let (incoming, _, _) = authenticated_invite(&mut engine)?;
    let id = incoming_id(&incoming)?;
    let local = "127.0.0.1:10000".parse()?;
    for call in [id.as_str(), "unknown"] {
        let refused = engine.answer(call, 0, local, 2);
        assert!(matches!(refused, Err(SipError::Capacity)));
    }
    assert_eq!(engine.answer(&id, 1, local, 2)?.datagrams.len(), 1);
    Ok(())
}

#[test]
fn an_unacknowledged_reply_doubles_its_wait_up_to_four_seconds() -> Result<(), SipError> {
    for accepted in [true, false] {
        let mut engine = Engine::new(config()?, [7; 32]);
        let (incoming, _, _) = authenticated_invite(&mut engine)?;
        let id = incoming_id(&incoming)?;
        let reply = if accepted {
            engine.answer(&id, 7, "127.0.0.1:10000".parse()?, 1_000)?
        } else {
            engine.reject(&id, RejectReason::NoRoute, 1_000)?
        };
        for due in [1_500, 2_500, 4_500, 8_500, 12_500] {
            assert!(engine.tick(due - 1)?.datagrams.is_empty());
            let repeated = engine.tick(due)?;
            assert_eq!(repeated.datagrams.len(), 1);
            assert_eq!(repeated.datagrams[0].bytes, reply.datagrams[0].bytes);
        }
    }
    Ok(())
}

#[test]
fn an_early_second_offer_waits_for_at_most_ten_seconds() -> Result<(), SipError> {
    for (seed, seconds) in [(0, "0"), (10, "10"), (11, "0"), (200, "2")] {
        let mut engine = Engine::new(config()?, [seed; 32]);
        let (incoming, wire, _) = authenticated_invite(&mut engine)?;
        let id = incoming_id(&incoming)?;
        let answered = engine.answer(&id, 7, "127.0.0.1:10000".parse()?, 3)?;
        let offer = direction_offer(&wire, &answered.datagrams[0].bytes, 3, 2, "sendonly")?;
        let refused = engine.receive(offer.as_bytes(), "127.0.0.1:5061".parse()?, 4)?;
        let SipMessage::Response(reply) =
            SipMessage::try_from(refused.datagrams[0].bytes.as_slice())?
        else {
            return Err(SipError::InvalidPacket);
        };
        assert_eq!(reply.status_code.code(), 500);
        let wait = reply
            .headers
            .iter()
            .find(|header| header.name() == "Retry-After");
        assert_eq!(wait.map(|header| header.value()), Some(seconds));
    }
    Ok(())
}
