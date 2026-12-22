use super::{authenticated, config, descriptions, invite, outbound};
use rsipstack::sip::{HeadersExt, Request, Response, SipMessage};
use rusterisk_sip::{Direction, Engine, Output, Session, SipError, SipEvent, WebRtcDescription};

fn local_offer() -> String {
    descriptions::offer()
        .replace("o=- 1 1 IN", "o=- 20 9 IN")
        .replace("a=ice-ufrag:peer", "a=ice-ufrag:local")
        .replace(
            "PrivateIcePasswordForPeer22",
            "PrivateIcePasswordForLocal22",
        )
        .replace(&"00:".repeat(31), &"11:".repeat(31))
        + "a=tls-id:LocalEstablishedDtlsId22\r\n"
}

fn peer_offer() -> String {
    descriptions::offer() + "a=tls-id:RemoteEstablishedDtlsId2\r\n"
}

fn response(output: &Output) -> Result<Response, SipError> {
    let bytes = &output
        .datagrams
        .first()
        .ok_or(SipError::InvalidPacket)?
        .bytes;
    match SipMessage::try_from(std::str::from_utf8(bytes)?)? {
        SipMessage::Response(response) => Ok(response),
        SipMessage::Request(_) => Err(SipError::InvalidPacket),
    }
}

fn assert_answer(
    output: &Output,
    direction: Direction,
    version: u64,
) -> Result<Response, SipError> {
    let response = response(output)?;
    assert_eq!(response.status_code.code(), 200);
    let body = std::str::from_utf8(&response.body)?;
    assert!(body.contains(&format!("o=- 20 {version} IN")));
    assert!(body.contains("a=ice-ufrag:local\r\n"));
    assert!(body.contains("a=ice-pwd:PrivateIcePasswordForLocal22\r\n"));
    assert!(body.contains(&format!("a=fingerprint:sha-256 {}00", "11:".repeat(31))));
    assert!(body.contains("a=tls-id:LocalEstablishedDtlsId22\r\n"));
    assert!(body.contains("a=setup:active\r\n"));
    let session = Session::parse(body, &[rusterisk_config::Codec::Pcmu])?;
    assert_eq!(session.direction, direction);
    Ok(response)
}

fn acknowledge(engine: &mut Engine, response: &Response, sequence: u32) -> Result<(), SipError> {
    let contact =
        rsipstack::sip::headers::typed::Contact::parse(response.contact_header()?.value())?;
    let ack = format!("ACK {} SIP/2.0\r\nVia: SIP/2.0/UDP 127.0.0.1:5061;branch=z9hG4bK-direction-ack-{sequence};rport\r\nFrom: {}\r\nTo: {}\r\nCall-ID: {}\r\nCSeq: {sequence} ACK\r\nMax-Forwards: 70\r\nContent-Length: 0\r\n\r\n", contact.uri, response.from_header()?.value(), response.to_header()?.value(), response.call_id_header()?.value());
    engine.receive(
        ack.as_bytes(),
        "127.0.0.1:5061".parse()?,
        u64::from(sequence) + 4,
    )?;
    Ok(())
}

const DIRECTIONS: [(&str, &str, Option<Direction>); 16] = [
    ("sendonly", "sendrecv", None),
    ("sendonly", "sendonly", None),
    ("sendonly", "recvonly", Some(Direction::SendOnly)),
    ("sendonly", "inactive", Some(Direction::Inactive)),
    ("recvonly", "sendrecv", None),
    ("recvonly", "sendonly", Some(Direction::RecvOnly)),
    ("recvonly", "recvonly", None),
    ("recvonly", "inactive", Some(Direction::Inactive)),
    ("inactive", "sendrecv", None),
    ("inactive", "sendonly", None),
    ("inactive", "recvonly", None),
    ("inactive", "inactive", Some(Direction::Inactive)),
    ("sendrecv", "sendrecv", Some(Direction::SendRecv)),
    ("sendrecv", "sendonly", Some(Direction::RecvOnly)),
    ("sendrecv", "recvonly", Some(Direction::SendOnly)),
    ("sendrecv", "inactive", Some(Direction::Inactive)),
];

fn local_answer(direction: &str) -> Result<WebRtcDescription, SipError> {
    WebRtcDescription::parse(
        &local_offer()
            .replace("a=setup:actpass", "a=setup:active")
            .replace("a=sendrecv", &format!("a={direction}")),
    )
}

#[test]
fn a_local_answer_cannot_widen_the_offer_or_consume_it_on_failure() -> Result<(), SipError> {
    for (offer, answer, accepted) in DIRECTIONS {
        if accepted.is_some() {
            continue;
        }
        let mut engine = Engine::new(config(true)?, [7; 32]);
        let body = peer_offer().replace("a=sendrecv", &format!("a={offer}"));
        let incoming = authenticated(&mut engine, &body)?;
        let [SipEvent::Incoming { id, session, .. }] = &incoming.events[..] else {
            return Err(SipError::InvalidPacket);
        };
        let local = "127.0.0.1:10000".parse()?;
        let invalid = local_answer(answer)?;
        assert!(matches!(
            engine.progress_with_sdp(id, 7, local, &invalid, 2),
            Err(SipError::Unsupported)
        ));
        assert!(matches!(
            engine.answer_with_sdp(id, 7, local, &invalid, 3),
            Err(SipError::Unsupported)
        ));
        assert_eq!(
            engine.pending(id).map(|invite| &invite.session),
            Some(session)
        );
        assert!(engine.active_session(id, 7).is_none());
        let retry = engine.answer_with_sdp(id, 7, local, &local_answer("inactive")?, 4)?;
        assert_answer(&retry, Direction::Inactive, 9)?;
    }
    Ok(())
}

#[test]
fn an_answer_can_restrict_the_negotiated_peer_direction() -> Result<(), SipError> {
    for (offer, answer, accepted) in DIRECTIONS {
        let Some(expected) = accepted else {
            continue;
        };
        let mut engine = Engine::new(config(true)?, [7; 32]);
        let body = peer_offer().replace("a=sendrecv", &format!("a={offer}"));
        let incoming = authenticated(&mut engine, &body)?;
        let [SipEvent::Incoming { id, .. }] = &incoming.events[..] else {
            return Err(SipError::InvalidPacket);
        };
        let local = "127.0.0.1:10000".parse()?;
        let description = local_answer(answer)?;
        let early = engine.progress_with_sdp(id, 7, local, &description, 2)?;
        assert_eq!(response(&early)?.status_code.code(), 183);
        let result = engine.answer_with_sdp(id, 7, local, &description, 3)?;
        assert_eq!(response(&result)?.body, response(&early)?.body);
        let [SipEvent::Answered { session, .. }] = &result.events[..] else {
            return Err(SipError::InvalidPacket);
        };
        assert_eq!(session.direction, expected, "{offer} / {answer}");
        assert_eq!(engine.active_session(id, 7), Some(session));
    }
    Ok(())
}

fn refresh(
    engine: &mut Engine,
    initial: &Response,
    body: &str,
    sequence: u32,
) -> Result<Output, SipError> {
    let request = invite(body, "", sequence).replace(
        "To: <sip:100@localhost>",
        &format!("To: {}", initial.to_header()?.value()),
    );
    engine.receive(
        request.as_bytes(),
        "127.0.0.1:5061".parse()?,
        u64::from(sequence) + 4,
    )
}

#[test]
fn repeating_an_answer_version_preserves_the_entire_description() -> Result<(), SipError> {
    let mut engine = Engine::new(config(true)?, [7; 32]);
    let body = peer_offer();
    let incoming = authenticated(&mut engine, &body)?;
    let [SipEvent::Incoming { id, .. }] = &incoming.events[..] else {
        return Err(SipError::InvalidPacket);
    };
    let local = "127.0.0.1:10000".parse()?;
    let answer = engine.answer_with_sdp(id, 7, local, &local_answer("sendrecv")?, 2)?;
    let initial = response(&answer)?;
    acknowledge(&mut engine, &initial, 2)?;
    for sequence in [3, 4] {
        let output = refresh(&mut engine, &initial, &body, sequence)?;
        let repeated = assert_answer(&output, Direction::SendRecv, 9)?;
        assert!(output.events.is_empty());
        assert!(repeated.body == initial.body);
        acknowledge(&mut engine, &repeated, sequence)?;
    }
    Ok(())
}

#[test]
fn peer_refresh_and_resume_cannot_lift_a_restriction_in_the_local_answer() -> Result<(), SipError> {
    let mut engine = Engine::new(config(true)?, [7; 32]);
    let incoming = authenticated(&mut engine, &peer_offer())?;
    let [SipEvent::Incoming { id, .. }] = &incoming.events[..] else {
        return Err(SipError::InvalidPacket);
    };
    let local = "127.0.0.1:10000".parse()?;
    let answer = engine.answer_with_sdp(id, 7, local, &local_answer("recvonly")?, 2)?;
    let initial = response(&answer)?;
    acknowledge(&mut engine, &initial, 2)?;
    for (sequence, version, offer, local, peer) in [
        (3, 9, "sendrecv", Direction::RecvOnly, Direction::SendOnly),
        (4, 10, "recvonly", Direction::Inactive, Direction::Inactive),
        (5, 11, "sendrecv", Direction::RecvOnly, Direction::SendOnly),
    ] {
        let body = peer_offer()
            .replace("o=- 1 1 IN", &format!("o=- 1 {} IN", sequence - 2))
            .replace("a=sendrecv", &format!("a={offer}"));
        let output = refresh(&mut engine, &initial, &body, sequence)?;
        assert_eq!(
            engine.active_session(id, 7).map(|s| s.direction),
            Some(peer)
        );
        let reply = assert_answer(&output, local, version)?;
        if sequence == 3 {
            assert!(output.events.is_empty());
        } else {
            assert!(
                matches!(output.events.as_slice(), [SipEvent::PeerDirection { direction, .. }] if *direction == peer)
            );
        }
        acknowledge(&mut engine, &reply, sequence)?;
    }
    Ok(())
}

#[test]
fn a_plain_media_address_without_a_control_port_never_creates_an_outgoing_call(
) -> Result<(), SipError> {
    let mut engine = Engine::new(config(false)?, [7; 32]);
    for local in ["127.0.0.1:65535", "[::1]:65535"] {
        let mut call = outbound()?;
        call.local_rtp = local.parse()?;
        assert!(matches!(
            engine.originate(call, 0),
            Err(SipError::Unsupported)
        ));
        assert!(engine.tick(500)?.datagrams.is_empty());
    }
    let output = engine.originate(outbound()?, 1000)?;
    assert_eq!(output.datagrams.len(), 1);
    Ok(())
}

#[test]
fn browser_answers_match_the_offer_connection_instead_of_the_signaling_socket(
) -> Result<(), SipError> {
    for (offer, answer, accepted) in [
        ("IP4 0.0.0.0", "IP6 ::", false),
        ("IP6 ::", "IP4 0.0.0.0", false),
        ("IP6 ::", "IP6 ::", true),
    ] {
        let mut engine = Engine::new(config(true)?, [7; 32]);
        let body = peer_offer().replace("IP4 0.0.0.0", offer);
        let incoming = authenticated(&mut engine, &body)?;
        let [SipEvent::Incoming { id, .. }] = &incoming.events[..] else {
            return Err(SipError::InvalidPacket);
        };
        let description = WebRtcDescription::parse(
            &local_answer("sendrecv")?
                .as_str()
                .replace("IP4 0.0.0.0", answer),
        )?;
        let result = engine.answer_with_sdp(id, 7, "127.0.0.1:10000".parse()?, &description, 2);
        if accepted {
            assert_eq!(response(&result?)?.status_code.code(), 200);
        } else {
            assert!(matches!(result, Err(SipError::Unsupported)));
            assert!(engine.pending(id).is_some());
        }
    }
    Ok(())
}

#[test]
fn a_remote_answer_cannot_switch_the_offered_address_family() -> Result<(), SipError> {
    use rsipstack::sip::Method;

    for (webrtc, offer, answer, accepted) in [
        (false, "IP4 127.0.0.1", "IP6 ::1", false),
        (false, "IP6 ::1", "IP4 127.0.0.1", false),
        (false, "IP6 ::1", "IP6 ::1", true),
        (true, "IP4 0.0.0.0", "IP6 ::", false),
        (true, "IP6 ::", "IP4 0.0.0.0", false),
        (true, "IP6 ::", "IP6 ::", true),
    ] {
        let mut engine = Engine::new(config(webrtc)?, [7; 32]);
        let (output, body) = if webrtc {
            let description =
                WebRtcDescription::parse(&local_offer().replace("IP4 0.0.0.0", offer))?;
            let body = peer_offer()
                .replace("a=setup:actpass", "a=setup:passive")
                .replace("IP4 0.0.0.0", answer);
            (
                engine.originate_with_sdp(outbound()?, &description, 0)?,
                body,
            )
        } else {
            let mut call = outbound()?;
            if offer.starts_with("IP6") {
                call.local_rtp = "[::1]:10000".parse()?;
            }
            let body = format!("v=0\r\no=- 1 1 IN {answer}\r\ns=call\r\nt=0 0\r\nm=audio 10002 RTP/AVP 0\r\nc=IN {answer}\r\n");
            (engine.originate(call, 0)?, body)
        };
        let packet = output.datagrams.first().ok_or(SipError::InvalidPacket)?;
        let SipMessage::Request(request) = SipMessage::try_from(packet.bytes.as_slice())? else {
            return Err(SipError::InvalidPacket);
        };
        assert!(std::str::from_utf8(&request.body)?.contains(&format!("c=IN {offer}\r\n")));
        let reply = successful_response(&request, &body)?;
        let result = engine.receive(reply.as_bytes(), packet.peer, 1)?;
        if accepted {
            assert_eq!(methods(&result)?, [Method::Ack]);
            assert!(matches!(
                result.events.as_slice(),
                [SipEvent::Answered { .. }]
            ));
        } else {
            assert_eq!(methods(&result)?, [Method::Ack, Method::Bye]);
            assert!(engine.active_session("browser-call", 7).is_none());
        }
    }
    Ok(())
}

fn negotiate_formats(offer: &str, answer: &str) -> Result<Output, SipError> {
    let mut engine = Engine::new(config(true)?, [7; 32]);
    let description = WebRtcDescription::parse(offer)?;
    let output = engine.originate_with_sdp(outbound()?, &description, 0)?;
    let packet = output.datagrams.first().ok_or(SipError::InvalidPacket)?;
    let SipMessage::Request(request) = SipMessage::try_from(packet.bytes.as_slice())? else {
        return Err(SipError::InvalidPacket);
    };
    let body = answer.replace("a=setup:actpass", "a=setup:passive");
    let reply = successful_response(&request, &body)?;
    engine.receive(reply.as_bytes(), packet.peer, 1)
}

#[test]
fn the_answer_may_list_extra_codecs_but_only_a_common_format_can_carry_speech(
) -> Result<(), SipError> {
    use rsipstack::sip::Method;
    use rusterisk_config::Codec;

    // RFC 3264 section 6.1 permits additional formats in a two-way answer.
    let offer = local_offer()
        .replace("111 0 8 101", "8 101")
        .replace("a=rtpmap:0 PCMU/8000\r\n", "")
        .replace("a=rtpmap:111 opus/48000/2\r\n", "");
    let accepted = negotiate_formats(&offer, &peer_offer())?;
    let [SipEvent::Answered { session, .. }] = accepted.events.as_slice() else {
        return Err(SipError::InvalidPacket);
    };
    assert_eq!(session.codec, Codec::Pcma);
    assert_eq!(session.payload_type, 8);
    for incompatible in [
        peer_offer()
            .replace("111 0 8 101", "111 0 101")
            .replace("a=rtpmap:8 PCMA/8000\r\n", ""),
        peer_offer().replace("a=rtpmap:8 PCMA/8000", "a=rtpmap:8 PCMU/8000"),
    ] {
        let rejected = negotiate_formats(&offer, &incompatible)?;
        assert_eq!(methods(&rejected)?, [Method::Ack, Method::Bye]);
        assert!(matches!(
            rejected.events.as_slice(),
            [SipEvent::Ended { cause: 21, .. }]
        ));
    }
    Ok(())
}

fn digit_mask(output: &Output) -> Result<Option<u16>, SipError> {
    let [SipEvent::Answered { session, .. }] = output.events.as_slice() else {
        return Err(SipError::InvalidPacket);
    };
    Ok(session.telephone.map(|format| format.events()))
}

#[test]
fn keypad_events_require_a_common_payload_clock_and_event_set_in_both_roles() -> Result<(), SipError>
{
    for (extra, expected) in [
        ("a=fmtp:101 2-5\r\n", Some(0b1100)),
        ("a=fmtp:101 4-9\r\n", None),
        ("", Some(0b1111)),
    ] {
        let local = local_offer().replace("a=fmtp:101 0-15", "a=fmtp:101 0-3");
        let peer = peer_offer().replace("a=fmtp:101 0-15\r\n", extra);
        assert_eq!(digit_mask(&negotiate_formats(&local, &peer)?)?, expected);
        let mut engine = Engine::new(config(true)?, [7; 32]);
        let incoming = authenticated(&mut engine, &peer)?;
        let [SipEvent::Incoming { id, .. }] = &incoming.events[..] else {
            return Err(SipError::InvalidPacket);
        };
        let description =
            WebRtcDescription::parse(&local.replace("a=setup:actpass", "a=setup:active"))?;
        let answer = engine.answer_with_sdp(id, 7, "127.0.0.1:10000".parse()?, &description, 2)?;
        assert_eq!(digit_mask(&answer)?, expected);
        let initial = response(&answer)?;
        acknowledge(&mut engine, &initial, 2)?;
        let output = refresh(&mut engine, &initial, &peer, 3)?;
        let repeated = response(&output)?;
        assert_eq!(repeated.status_code.code(), 200);
        assert!(repeated.body == initial.body);
        let session = engine
            .active_session(id, 7)
            .ok_or(SipError::InvalidPacket)?;
        assert_eq!(session.telephone.map(|format| format.events()), expected);
    }
    for answer in [
        peer_offer().replace("telephone-event/8000", "telephone-event/48000"),
        peer_offer()
            .replace("8 101", "8 102")
            .replace("rtpmap:101", "rtpmap:102")
            .replace("fmtp:101", "fmtp:102"),
    ] {
        assert_eq!(
            digit_mask(&negotiate_formats(&local_offer(), &answer)?)?,
            None
        );
    }
    Ok(())
}

#[test]
fn incoming_direction_answers_keep_local_security_and_established_roles() -> Result<(), SipError> {
    let mut engine = Engine::new(config(true)?, [7; 32]);
    let incoming = authenticated(&mut engine, &peer_offer())?;
    let id = incoming
        .events
        .iter()
        .find_map(|event| match event {
            SipEvent::Incoming { id, .. } => Some(id.clone()),
            SipEvent::AttendedTransferRequested { .. }
            | SipEvent::ForkTeardownFailed { .. }
            | SipEvent::BlindTransferRequested { .. }
            | SipEvent::ReferSubscriptionEnded { .. }
            | SipEvent::EndpointContact { .. }
            | SipEvent::PeerDirection { .. }
            | SipEvent::DtmfReceived { .. }
            | SipEvent::Ringing { .. }
            | SipEvent::Answered { .. }
            | SipEvent::Ended { .. }
            | SipEvent::IncomingEnded { .. } => None,
        })
        .ok_or(SipError::InvalidPacket)?;
    let local =
        WebRtcDescription::parse(&local_offer().replace("a=setup:actpass", "a=setup:active"))?;
    let initial = engine.answer_with_sdp(&id, 7, "127.0.0.1:10000".parse()?, &local, 2)?;
    let initial = response(&initial)?;
    acknowledge(&mut engine, &initial, 2)?;
    for (sequence, direction, expected, peer_direction, setup) in [
        (
            3,
            "sendonly",
            Direction::RecvOnly,
            Direction::SendOnly,
            "actpass",
        ),
        (
            4,
            "recvonly",
            Direction::SendOnly,
            Direction::RecvOnly,
            "passive",
        ),
        (
            5,
            "inactive",
            Direction::Inactive,
            Direction::Inactive,
            "actpass",
        ),
        (
            6,
            "sendrecv",
            Direction::SendRecv,
            Direction::SendRecv,
            "passive",
        ),
    ] {
        let body = peer_offer()
            .replace("o=- 1 1 IN", &format!("o=- 1 {} IN", sequence - 1))
            .replace("a=sendrecv", &format!("a={direction}"))
            .replace("a=setup:actpass", &format!("a=setup:{setup}"));
        let output = refresh(&mut engine, &initial, &body, sequence)?;
        let answered = assert_answer(&output, expected, u64::from(sequence + 7))?;
        assert!(
            matches!(output.events.as_slice(), [SipEvent::PeerDirection { id: actual, generation: 7, direction }] if actual == &id && *direction == peer_direction)
        );
        acknowledge(&mut engine, &answered, sequence)?;
    }
    Ok(())
}

#[test]
fn a_peer_reoffer_cannot_lift_a_restriction_in_the_local_offer() -> Result<(), SipError> {
    let mut engine = Engine::new(config(true)?, [7; 32]);
    let offer = WebRtcDescription::parse(&local_offer().replace("a=sendrecv", "a=sendonly"))?;
    let output = engine.originate_with_sdp(outbound()?, &offer, 0)?;
    let packet = output.datagrams.first().ok_or(SipError::InvalidPacket)?;
    let SipMessage::Request(request) = SipMessage::try_from(packet.bytes.as_slice())? else {
        return Err(SipError::InvalidPacket);
    };
    let answer = peer_offer()
        .replace("a=sendrecv", "a=recvonly")
        .replace("a=setup:actpass", "a=setup:passive");
    let reply = successful_response(&request, &answer)?;
    let accepted = engine.receive(reply.as_bytes(), packet.peer, 1)?;
    assert!(matches!(
        accepted.events.as_slice(),
        [SipEvent::Answered { .. }]
    ));
    let offer = peer_offer().replace("o=- 1 1 IN", "o=- 1 2 IN");
    let request = reoffer(&request, &offer, 1)?;
    let updated = engine.receive(request.as_bytes(), packet.peer, 2)?;
    assert!(updated.events.is_empty());
    assert_answer(&updated, Direction::SendOnly, 10)?;
    assert_eq!(
        engine
            .active_session("browser-call", 7)
            .map(|s| s.direction),
        Some(Direction::RecvOnly)
    );
    Ok(())
}

fn outgoing_dialog() -> Result<(Engine, Request, String), SipError> {
    let body = peer_offer().replace("a=setup:actpass", "a=setup:passive");
    let (engine, request) = outgoing_with_answer(&body)?;
    Ok((engine, request, body))
}

fn successful_response(request: &Request, body: &str) -> Result<String, SipError> {
    let answer = format!("SIP/2.0 200 OK\r\nVia: {}\r\nFrom: {}\r\nTo: {};tag=peer\r\nCall-ID: {}\r\nCSeq: {}\r\nContact: <sip:phone@127.0.0.1:5061>\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{body}", request.top_via_header()?.value(), request.from_header()?.value(), request.to_header()?.value(), request.call_id_header()?.value(), request.cseq_header()?.value(), body.len());
    Ok(answer)
}

fn methods(output: &Output) -> Result<Vec<rsipstack::sip::Method>, SipError> {
    output
        .datagrams
        .iter()
        .map(|packet| {
            assert_eq!(packet.peer, "127.0.0.1:5061".parse()?);
            match SipMessage::try_from(packet.bytes.as_slice())? {
                SipMessage::Request(request) => Ok(request.method),
                SipMessage::Response(_) => Err(SipError::InvalidPacket),
            }
        })
        .collect()
}

#[test]
fn a_successful_remote_answer_must_respect_the_local_offer() -> Result<(), SipError> {
    use rsipstack::sip::Method;

    for (offer, answer, accepted) in DIRECTIONS {
        let mut engine = Engine::new(config(true)?, [7; 32]);
        let description =
            WebRtcDescription::parse(&local_offer().replace("a=sendrecv", &format!("a={offer}")))?;
        let output = engine.originate_with_sdp(outbound()?, &description, 0)?;
        let packet = output.datagrams.first().ok_or(SipError::InvalidPacket)?;
        let SipMessage::Request(request) = SipMessage::try_from(packet.bytes.as_slice())? else {
            return Err(SipError::InvalidPacket);
        };
        let body = peer_offer()
            .replace("a=setup:actpass", "a=setup:passive")
            .replace("a=sendrecv", &format!("a={answer}"));
        let reply = successful_response(&request, &body)?;
        let result = engine.receive(reply.as_bytes(), packet.peer, 1)?;
        let active = engine.active_session("browser-call", 7);
        if accepted.is_some() {
            assert_eq!(methods(&result)?, [Method::Ack]);
            let [SipEvent::Answered { session, .. }] = result.events.as_slice() else {
                return Err(SipError::InvalidPacket);
            };
            assert_eq!(active, Some(session));
            assert_eq!(
                session.direction,
                match answer {
                    "sendrecv" => Direction::SendRecv,
                    "sendonly" => Direction::SendOnly,
                    "recvonly" => Direction::RecvOnly,
                    "inactive" => Direction::Inactive,
                    _ => return Err(SipError::InvalidPacket),
                }
            );
        } else {
            assert_eq!(
                methods(&result)?,
                [Method::Ack, Method::Bye],
                "{offer} / {answer}"
            );
            assert!(matches!(
                result.events.as_slice(),
                [SipEvent::Ended {
                    generation: 7,
                    cause: 21,
                    ..
                }]
            ));
            assert!(active.is_none());
        }
        let duplicate = engine.receive(reply.as_bytes(), packet.peer, 2)?;
        assert_eq!(methods(&duplicate)?, [Method::Ack]);
        assert!(duplicate.events.is_empty());
    }
    Ok(())
}

fn outgoing_with_answer(body: &str) -> Result<(Engine, Request), SipError> {
    let mut engine = Engine::new(config(true)?, [7; 32]);
    let description = WebRtcDescription::parse(&local_offer())?;
    let output = engine.originate_with_sdp(outbound()?, &description, 0)?;
    let packet = output.datagrams.first().ok_or(SipError::InvalidPacket)?;
    let SipMessage::Request(request) = SipMessage::try_from(std::str::from_utf8(&packet.bytes)?)?
    else {
        return Err(SipError::InvalidPacket);
    };
    let answer = successful_response(&request, body)?;
    let answered = engine.receive(answer.as_bytes(), packet.peer, 1)?;
    assert!(matches!(
        answered.events.as_slice(),
        [SipEvent::Answered { .. }]
    ));
    Ok((engine, request))
}

fn reoffer(invitation: &Request, body: &str, sequence: u32) -> Result<String, SipError> {
    let local =
        rsipstack::sip::headers::typed::Contact::parse(invitation.contact_header()?.value())?;
    Ok(format!("INVITE {} SIP/2.0\r\nVia: SIP/2.0/UDP 127.0.0.1:5061;branch=z9hG4bK-direction-{sequence};rport\r\nFrom: {};tag=peer\r\nTo: {}\r\nCall-ID: {}\r\nCSeq: {sequence} INVITE\r\nContact: <sip:phone@127.0.0.1:5061>\r\nMax-Forwards: 70\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{body}", local.uri, invitation.to_header()?.value(), invitation.from_header()?.value(), invitation.call_id_header()?.value(), body.len()))
}

#[test]
fn a_non_session_reoffer_preserves_outgoing_audio() -> Result<(), SipError> {
    let (mut engine, invite, _) = outgoing_dialog()?;
    let before = engine
        .active_session("browser-call", 7)
        .cloned()
        .ok_or(SipError::InvalidPacket)?;
    let body = peer_offer()
        .replace("o=- 1 1 IN", "o=- 1 2 IN")
        .replace("a=sendrecv", "a=inactive");
    let request = reoffer(&invite, &body, 1)?
        .replace("Content-Type: application/sdp", "Content-Type: text/plain");
    let output = engine.receive(request.as_bytes(), "127.0.0.1:5061".parse()?, 2)?;
    assert_eq!(response(&output)?.status_code.code(), 415);
    assert!(output.events.is_empty());
    assert_eq!(engine.active_session("browser-call", 7), Some(&before));
    Ok(())
}

#[test]
fn outgoing_direction_answers_keep_local_security_and_established_roles() -> Result<(), SipError> {
    let (mut engine, invitation, _) = outgoing_dialog()?;
    for (sequence, direction, expected, peer_direction) in [
        (1, "sendonly", Direction::RecvOnly, Direction::SendOnly),
        (2, "recvonly", Direction::SendOnly, Direction::RecvOnly),
        (3, "inactive", Direction::Inactive, Direction::Inactive),
        (4, "sendrecv", Direction::SendRecv, Direction::SendRecv),
    ] {
        let body = peer_offer()
            .replace("o=- 1 1 IN", &format!("o=- 1 {} IN", sequence + 1))
            .replace("a=sendrecv", &format!("a={direction}"));
        let request = reoffer(&invitation, &body, sequence)?;
        let output = engine.receive(
            request.as_bytes(),
            "127.0.0.1:5061".parse()?,
            u64::from(sequence + 1),
        )?;
        let answered = assert_answer(&output, expected, u64::from(sequence + 9))?;
        assert!(
            matches!(output.events.as_slice(), [SipEvent::PeerDirection { id, generation: 7, direction }] if id == "browser-call" && *direction == peer_direction)
        );
        acknowledge(&mut engine, &answered, sequence)?;
    }
    Ok(())
}

#[test]
fn direction_updates_refuse_security_or_media_replacement_without_changing_the_session(
) -> Result<(), SipError> {
    for (previous, replacement) in [
        ("a=ice-ufrag:peer", "a=ice-ufrag:other"),
        (
            "PrivateIcePasswordForPeer22",
            "ReplacementIcePasswordForPeer22",
        ),
        ("RemoteEstablishedDtlsId2", "ReplacementEstablishedId22"),
        ("a=fingerprint:sha-256 00:", "a=fingerprint:sha-256 22:"),
        ("a=setup:actpass", "a=setup:active"),
        ("m=audio 9", "m=audio 10002"),
        ("a=rtpmap:0 PCMU/8000", "a=rtpmap:0 PCMA/8000"),
        ("a=fmtp:101 0-15", "a=fmtp:101 0-7"),
        ("telephone-event/8000", "telephone-event/48000"),
    ] {
        let (mut engine, invitation, _) = outgoing_dialog()?;
        let body = peer_offer()
            .replace("o=- 1 1 IN", "o=- 1 2 IN")
            .replace("a=sendrecv", "a=inactive")
            .replace(previous, replacement);
        let request = reoffer(&invitation, &body, 1)?;
        let output = engine.receive(request.as_bytes(), "127.0.0.1:5061".parse()?, 2)?;
        assert_eq!(response(&output)?.status_code.code(), 488);
        assert!(output.events.is_empty());
        let session = engine
            .active_session("browser-call", 7)
            .ok_or(SipError::InvalidPacket)?;
        assert_eq!(session.direction, Direction::SendRecv);
    }
    Ok(())
}

#[test]
fn legacy_direction_answers_omit_unnegotiated_tls_identifiers() -> Result<(), SipError> {
    let answer = descriptions::offer().replace("a=setup:actpass", "a=setup:passive");
    let (mut engine, invitation) = outgoing_with_answer(&answer)?;
    let body = answer
        .replace("o=- 1 1 IN", "o=- 1 2 IN")
        .replace("a=sendrecv", "a=inactive");
    let output = engine.receive(
        reoffer(&invitation, &body, 1)?.as_bytes(),
        "127.0.0.1:5061".parse()?,
        2,
    )?;
    let response = response(&output)?;
    assert_eq!(response.status_code.code(), 200);
    let body = std::str::from_utf8(&response.body)?;
    assert!(!body.lines().any(|line| line.starts_with("a=tls-id:")));
    assert!(body.contains("a=setup:active\r\n"));
    assert!(body.contains("a=ice-ufrag:local\r\n"));
    Ok(())
}

#[test]
fn initial_legacy_answers_omit_unnegotiated_tls_identifiers() -> Result<(), SipError> {
    let mut engine = Engine::new(config(true)?, [7; 32]);
    let incoming = authenticated(&mut engine, &descriptions::offer())?;
    let id = incoming
        .events
        .iter()
        .find_map(|event| {
            if let SipEvent::Incoming { id, .. } = event {
                Some(id.clone())
            } else {
                None
            }
        })
        .ok_or(SipError::InvalidPacket)?;
    let description =
        WebRtcDescription::parse(&local_offer().replace("a=setup:actpass", "a=setup:active"))?;
    let output = engine.answer_with_sdp(&id, 7, "127.0.0.1:10000".parse()?, &description, 2)?;
    let response = response(&output)?;
    assert_eq!(response.status_code.code(), 200);
    let body = std::str::from_utf8(&response.body)?;
    assert!(!body.lines().any(|line| line.starts_with("a=tls-id:")));
    assert!(body.contains("a=ice-ufrag:local\r\n"));
    assert!(body.contains("a=setup:active\r\n"));
    Ok(())
}
