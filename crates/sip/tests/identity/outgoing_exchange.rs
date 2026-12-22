use super::{answered, challenge_invite, config, outbound, provisional, request};
use rsipstack::sip::{HeadersExt, Method};
use rusterisk_sip::{Engine, SipError, SipEvent};

fn calling() -> Result<(Engine, Vec<u8>), SipError> {
    let mut config = config()?;
    config.aors[0].contact = Some("sip:phone@127.0.0.1:5061".into());
    config.endpoints[0].outbound_auth.push("a".into());
    let mut engine = Engine::new(config, [9; 32]);
    let invite = engine.originate(outbound()?, 0)?.datagrams.remove(0).bytes;
    Ok((engine, invite))
}

#[test]
fn an_unanswered_invitation_doubles_its_wait_until_it_ends() -> Result<(), SipError> {
    let (mut engine, invite) = calling()?;
    for due in [500, 1_500, 3_500, 7_500, 15_500, 31_500] {
        assert!(engine.tick(due - 1)?.datagrams.is_empty());
        let repeated = engine.tick(due)?;
        assert_eq!(repeated.datagrams.len(), 1);
        assert_eq!(repeated.datagrams[0].bytes, invite);
    }
    assert!(engine.tick(31_999)?.events.is_empty());
    let ended = engine.tick(32_000)?;
    assert!(matches!(
        ended.events.as_slice(),
        [SipEvent::Ended { cause: 19, .. }]
    ));
    Ok(())
}

#[test]
fn a_repeated_challenge_is_acknowledged_until_its_record_expires() -> Result<(), SipError> {
    let (mut engine, invite) = calling()?;
    let peer = "127.0.0.1:5061".parse()?;
    let challenge = challenge_invite(&invite, false)?;
    let challenged = engine.receive(&challenge, peer, 1)?;
    let repeated = engine.receive(&challenge, peer, 32_000)?;
    assert_eq!(repeated.datagrams.len(), 1);
    assert_eq!(repeated.datagrams[0].bytes, challenged.datagrams[0].bytes);
    assert!(engine
        .receive(&challenge, peer, 32_001)?
        .datagrams
        .is_empty());
    engine.tick(32_000)?;
    assert_eq!(engine.retained().challenges, 1);
    engine.tick(32_001)?;
    assert_eq!(engine.retained().challenges, 0);
    Ok(())
}

#[test]
fn an_answer_needs_each_identity_of_its_invitation() -> Result<(), SipError> {
    let (mut engine, invite) = calling()?;
    let peer = "127.0.0.1:5061".parse()?;
    let answer = answered(&invite)?;
    let wire = std::str::from_utf8(&answer)?;
    for (own, other) in [
        ("CSeq: 1 INVITE", "CSeq: 2 INVITE"),
        (";branch=z9hG4bK", ";branch=z9hG4bKother"),
        ("\r\nFrom: ", "\r\nFrom: Other "),
    ] {
        let foreign = wire.replacen(own, other, 1);
        assert_ne!(foreign, wire);
        let ignored = engine.receive(foreign.as_bytes(), peer, 1)?;
        assert!(ignored.events.is_empty() && ignored.datagrams.is_empty());
    }
    let accepted = engine.receive(&answer, peer, 1)?;
    assert_eq!(accepted.datagrams.len(), 1);
    Ok(())
}

#[test]
fn a_redirection_is_acknowledged_in_its_transaction_and_ends_the_call() -> Result<(), SipError> {
    let (mut engine, invite) = calling()?;
    let reply = std::str::from_utf8(&provisional(&invite)?)?.replacen(
        "180 Ringing",
        "300 Multiple Choices",
        1,
    );
    let ended = engine.receive(reply.as_bytes(), "127.0.0.1:5061".parse()?, 1)?;
    assert!(matches!(
        ended.events.as_slice(),
        [SipEvent::Ended { cause: 21, .. }]
    ));
    assert_eq!(ended.datagrams.len(), 1);
    let ack = request(&ended.datagrams[0].bytes)?;
    assert_eq!(ack.method, Method::Ack);
    assert_eq!(ack.transaction_id()?, request(&invite)?.transaction_id()?);
    Ok(())
}

#[test]
fn only_another_accepting_peer_starts_a_second_dialog() -> Result<(), SipError> {
    let peer = "127.0.0.1:5061".parse()?;
    for (first, second, tag, replies) in [
        ("200 OK", "200 OK", "other", 2),
        ("200 OK", "202 Accepted", "callee", 0),
        ("200 OK", "486 Busy Here", "other", 0),
        ("486 Busy Here", "200 OK", "other", 0),
    ] {
        let (mut engine, invite) = calling()?;
        let answer = answered(&invite)?;
        let answer = std::str::from_utf8(&answer)?;
        engine.receive(answer.replacen("200 OK", first, 1).as_bytes(), peer, 1)?;
        let later =
            answer
                .replacen("200 OK", second, 1)
                .replacen("tag=callee", &format!("tag={tag}"), 1);
        let output = engine.receive(later.as_bytes(), peer, 2)?;
        assert_eq!(output.datagrams.len(), replies, "{first} {second}");
    }
    Ok(())
}
