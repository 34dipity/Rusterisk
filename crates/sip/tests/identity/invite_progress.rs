use super::{answered, config, outbound, provisional};
use rusterisk_sip::{Engine, SipError, SipEvent};

fn calling() -> Result<(Engine, Vec<u8>), SipError> {
    let mut settings = config()?;
    settings.aors[0].contact = Some("sip:phone@127.0.0.1:5061".into());
    let mut engine = Engine::new(settings, [9; 32]);
    let invite = engine.originate(outbound()?, 0)?.datagrams.remove(0).bytes;
    Ok((engine, invite))
}

fn reply(invite: &[u8], status: &str) -> Result<Vec<u8>, SipError> {
    let original = provisional(invite)?;
    let message = std::str::from_utf8(&original)?.replacen("180 Ringing", status, 1);
    Ok(message.into_bytes())
}

#[test]
fn a_delayed_first_provisional_starts_the_full_wait_for_a_cancelled_invitation(
) -> Result<(), SipError> {
    let (mut engine, invite) = calling()?;
    let peer = "127.0.0.1:5061".parse()?;
    assert!(engine.cancel("outgoing", 7, 1)?.datagrams.is_empty());
    let trying = reply(&invite, "100 Trying")?;
    let received = 31_999;
    let last = 63_997;
    let cancellation = engine.receive(&trying, peer, received)?;
    assert_eq!(cancellation.datagrams.len(), 1);
    assert!(cancellation.datagrams[0].bytes.starts_with(b"CANCEL "));
    assert!(engine.tick(received + 1)?.events.is_empty());
    let answered = answered(&invite)?;
    let late = engine.receive(&answered, peer, last)?;
    assert_eq!(late.datagrams.len(), 2);
    assert!(late.datagrams[0].bytes.starts_with(b"ACK "));
    assert!(late.datagrams[1].bytes.starts_with(b"BYE "));
    assert!(late.events.is_empty());
    let repeated = engine.receive(&answered, peer, last + 1)?;
    assert_eq!(repeated.datagrams.len(), 1);
    assert_eq!(repeated.datagrams[0].bytes, late.datagrams[0].bytes);
    assert!(repeated.events.is_empty());
    Ok(())
}

#[test]
fn a_closed_peer_ends_an_invitation_that_the_caller_still_wants() -> Result<(), SipError> {
    let peer = "127.0.0.1:5061".parse()?;
    for canceled in [false, true] {
        let (mut engine, invite) = calling()?;
        engine.receive(&reply(&invite, "100 Trying")?, peer, 1)?;
        if canceled {
            let output = engine.cancel("outgoing", 7, 2)?;
            assert!(output.datagrams[0].bytes.starts_with(b"CANCEL "));
        }
        let unrelated = engine.disconnected("127.0.0.1:5062".parse()?);
        assert!(unrelated.events.is_empty());
        let closed = engine.disconnected(peer).events;
        let ended = matches!(
            closed.as_slice(),
            [SipEvent::Ended { id, generation: 7, cause: 41 }] if id == "outgoing"
        );
        assert_eq!((ended, closed.is_empty()), (!canceled, canceled));
    }
    Ok(())
}

fn preview(invite: &[u8], tag: &str, direction: &str) -> Result<String, SipError> {
    let answer = answered(invite)?;
    Ok(std::str::from_utf8(&answer)?
        .replacen("200 OK", "183 Session Progress", 1)
        .replace("tag=callee", &format!("tag={tag}"))
        .replace("a=sendrecv", &format!("a={direction}")))
}

#[test]
fn only_the_first_session_description_on_the_selected_dialog_controls_media() -> Result<(), SipError>
{
    use rusterisk_sip::Direction;

    for (winner, expected) in [
        ("left", Direction::SendOnly),
        ("right", Direction::RecvOnly),
        ("third", Direction::SendRecv),
    ] {
        let (mut engine, invite) = calling()?;
        let peer = "127.0.0.1:5061".parse()?;
        for (now, tag, direction) in [
            (1, "left", "sendonly"),
            (2, "right", "recvonly"),
            (3, "left", "sendrecv"),
            (4, "right", "sendonly"),
        ] {
            let body = preview(&invite, tag, direction)?;
            let output = engine.receive(body.as_bytes(), peer, now)?;
            assert!(output.events.is_empty());
            assert!(output.datagrams.is_empty());
            assert!(engine.active_session("outgoing", 7).is_none());
        }
        let answer = answered(&invite)?;
        let final_reply =
            std::str::from_utf8(&answer)?.replace("tag=callee", &format!("tag={winner}"));
        let output = engine.receive(final_reply.as_bytes(), peer, 5)?;
        let [SipEvent::Answered { session, .. }] = output.events.as_slice() else {
            return Err(SipError::InvalidPacket);
        };
        assert_eq!(session.direction, expected);
        assert_eq!(engine.active_session("outgoing", 7), Some(session));
        let repeated = engine.receive(final_reply.as_bytes(), peer, 6)?;
        assert!(repeated.events.is_empty());
        assert_eq!(repeated.datagrams[0].bytes, output.datagrams[0].bytes);
    }
    Ok(())
}

#[test]
fn preview_capacity_preserves_known_branches_and_closes_an_unknown_winner() -> Result<(), SipError>
{
    use rusterisk_sip::Direction;

    for winner in [0, 15, 16] {
        let (mut engine, invite) = calling()?;
        let peer = "127.0.0.1:5061".parse()?;
        for branch in 0..=16 {
            let body = preview(&invite, &branch.to_string(), "recvonly")?;
            let output = engine.receive(body.as_bytes(), peer, branch + 1)?;
            assert!(output.events.is_empty());
        }
        let answer = answered(&invite)?;
        let final_reply =
            std::str::from_utf8(&answer)?.replace("tag=callee", &format!("tag={winner}"));
        let output = engine.receive(final_reply.as_bytes(), peer, 20)?;
        assert!(output.datagrams[0].bytes.starts_with(b"ACK "));
        if winner == 16 {
            assert!(matches!(
                output.events.as_slice(),
                [SipEvent::Ended { cause: 21, .. }]
            ));
            assert!(output.datagrams[1].bytes.starts_with(b"BYE "));
            assert!(engine.active_session("outgoing", 7).is_none());
        } else {
            let [SipEvent::Answered { session, .. }] = output.events.as_slice() else {
                return Err(SipError::InvalidPacket);
            };
            assert_eq!(session.direction, Direction::RecvOnly);
        }
    }
    Ok(())
}

#[test]
fn only_session_bodies_supply_a_preview() -> Result<(), SipError> {
    use rusterisk_sip::Direction;

    for (headers, expected) in [
        ("Content-Type: text/plain", Direction::SendRecv),
        (
            "Content-Type: application/sdp\r\nContent-Encoding: gzip",
            Direction::SendRecv,
        ),
        (
            "Content-Type: application/sdp\r\nContent-Disposition: render",
            Direction::SendRecv,
        ),
        (
            "Content-Type: application/sdp\r\nContent-Disposition: early-session",
            Direction::SendRecv,
        ),
        (
            "Content-Type: application/sdp\r\nContent-Disposition: Session;handling=required",
            Direction::SendOnly,
        ),
        ("c: Application/SDP", Direction::SendOnly),
    ] {
        let (mut engine, invite) = calling()?;
        let peer = "127.0.0.1:5061".parse()?;
        let body = preview(&invite, "callee", "sendonly")?
            .replace("Content-Type: application/sdp", headers);
        let provisional = engine.receive(body.as_bytes(), peer, 1)?;
        assert!(provisional.events.is_empty());
        let output = engine.receive(&answered(&invite)?, peer, 2)?;
        let [SipEvent::Answered { session, .. }] = output.events.as_slice() else {
            return Err(SipError::InvalidPacket);
        };
        assert_eq!(session.direction, expected);
    }
    Ok(())
}

#[test]
fn a_successful_invitation_needs_a_session_answer_even_after_a_preview() -> Result<(), SipError> {
    for early in [false, true] {
        for headers in [
            "",
            "Content-Type: text/plain\r\n",
            "Content-Type: application/sdp\r\ne: gzip\r\n",
            "Content-Type: application/sdp\r\nContent-Disposition: render\r\n",
            "Content-Type: application/sdp\r\nContent-Type: application/sdp\r\n",
        ] {
            let (mut engine, invite) = calling()?;
            let peer = "127.0.0.1:5061".parse()?;
            if early {
                let body = preview(&invite, "callee", "sendonly")?;
                let output = engine.receive(body.as_bytes(), peer, 1)?;
                assert!(output.events.is_empty());
            }
            let answer = answered(&invite)?;
            let response =
                std::str::from_utf8(&answer)?.replace("Content-Type: application/sdp\r\n", headers);
            let output = engine.receive(response.as_bytes(), peer, 2)?;
            assert!(matches!(
                output.events.as_slice(),
                [SipEvent::Ended { cause: 21, .. }]
            ));
            assert!(output.datagrams[0].bytes.starts_with(b"ACK "));
            assert!(output.datagrams[1].bytes.starts_with(b"BYE "));
            assert!(engine.active_session("outgoing", 7).is_none());
        }
    }
    Ok(())
}

#[test]
fn forwarding_queuing_and_other_progress_do_not_announce_ringing() -> Result<(), SipError> {
    for status in [
        "181 Call Is Being Forwarded",
        "182 Queued",
        "183 Session Progress",
        "188 Ringing",
    ] {
        let (mut engine, invite) = calling()?;
        let peer = "127.0.0.1:5061".parse()?;
        let output = engine.receive(&reply(&invite, status)?, peer, 1)?;
        assert!(output.events.is_empty(), "{status}");
        let cancelled = engine.cancel("outgoing", 7, 2)?;
        assert!(cancelled.datagrams[0].bytes.starts_with(b"CANCEL "));
        let late = engine.receive(&provisional(&invite)?, peer, 3)?;
        assert!(late.events.is_empty());
        assert!(late.datagrams.is_empty());
    }
    Ok(())
}

#[test]
fn trying_before_ringing_preserves_exactly_one_alert() -> Result<(), SipError> {
    let (mut engine, invite) = calling()?;
    let peer = "127.0.0.1:5061".parse()?;
    for (now, status, rings) in [
        (1, "100 Trying", false),
        (2, "183 Session Progress", false),
        (3, "180 Alerting", true),
        (4, "182 Queued", false),
        (5, "180 Ringing", false),
    ] {
        let output = engine.receive(&reply(&invite, status)?, peer, now)?;
        assert!(output.datagrams.is_empty());
        let alerts = output.events.iter().filter(
            |event| matches!(event, SipEvent::Ringing { id, generation: 7 } if id == "outgoing"),
        );
        assert_eq!(alerts.count(), usize::from(rings));
        assert_eq!(output.events.len(), usize::from(rings));
    }
    assert!(engine.tick(500)?.datagrams.is_empty());
    let final_reply = engine.receive(&answered(&invite)?, peer, 600)?;
    assert!(matches!(
        final_reply.events.as_slice(),
        [SipEvent::Answered { .. }]
    ));
    Ok(())
}
