pub mod profiles;
use md5::Md5;
use rsipstack::sip::{
    headers::{typed::WwwAuthenticate, untyped::ToTypedHeader},
    HeadersExt, Response, SipMessage,
};
use rusterisk_config::{Config, Protocol};
use rusterisk_sip::{
    Engine, Outbound, OutboundProfile, Output, ReachableAddress, SipError, SipEvent, StreamFlowId,
};
use sha2::Digest;
use std::net::SocketAddr;

fn listening_on(address: &str, phone: &str) -> Result<Config, SipError> {
    let mut config = profiles::phone("phone", "auth", "dynamic", "phone", "password")?;
    profiles::transport(&mut config, "signaling", Protocol::Udp);
    config.transports[0].bind = address.parse()?;
    config.aors[0].contact = Some(format!("sip:phone@{phone}"));
    Ok(config)
}

fn outbound(media: &str) -> Result<Outbound, SipError> {
    Ok(Outbound {
        id: "call".into(),
        generation: 1,
        endpoint: "phone".into(),
        caller: "100".into(),
        local_rtp: media.parse()?,
    })
}

#[test]
fn an_address_that_cannot_receive_a_request_is_refused() -> Result<(), SipError> {
    for address in [
        "0.0.0.0:5060",
        "[::]:5060",
        "[::ffff:0.0.0.0]:5060",
        "224.0.0.1:5060",
        "[ff02::1]:5060",
        "[::ffff:224.0.0.1]:5060",
        "192.0.2.15:0",
    ] {
        assert!(
            ReachableAddress::new(address.parse()?).is_err(),
            "{address}"
        );
    }
    for address in ["192.0.2.15:5060", "[2001:db8::15]:5060", "127.0.0.1:5060"] {
        assert_eq!(
            ReachableAddress::new(address.parse()?)?.to_string(),
            address
        );
    }
    Ok(())
}

#[test]
fn a_parsed_address_keeps_its_parts_and_follows_the_same_rule() -> Result<(), SipError> {
    for source in ["192.0.2.15:5060", "[2001:db8::15]:10000"] {
        let expected: SocketAddr = source.parse()?;
        let address: ReachableAddress = source.parse()?;
        assert_eq!(address, ReachableAddress::new(expected)?);
        assert_eq!(address.port(), expected.port());
        assert_eq!(SocketAddr::from(address), expected);
    }
    for source in [
        "0.0.0.0:5060",
        "[::]:10000",
        "192.0.2.15:0",
        "192.0.2.15",
        "",
    ] {
        assert!(source.parse::<ReachableAddress>().is_err(), "{source}");
    }
    Ok(())
}

#[test]
fn a_wildcard_listener_calls_a_phone_only_from_a_reachable_address() -> Result<(), SipError> {
    for (wildcard, phone, local, media, host) in [
        (
            "0.0.0.0:5060",
            "192.0.2.20:5061",
            "192.0.2.15:5060",
            "192.0.2.15:10000",
            "192.0.2.15",
        ),
        (
            "[::]:5060",
            "[2001:db8::20]:5061",
            "[2001:db8::15]:5060",
            "[2001:db8::15]:10000",
            "[2001:db8::15]",
        ),
    ] {
        let config = listening_on(wildcard, phone)?;
        let mut engine = Engine::new(config.clone(), [7; 32]);
        assert!(engine.originate(outbound(media)?, 0).is_err());

        let prepared = engine
            .prepare_outbound(OutboundProfile::capture(&config, "phone")?, 0)?
            .advertise(ReachableAddress::new(local.parse()?)?);
        let output = engine.originate_prepared(outbound(media)?, prepared, None, None, 0)?;
        let invite = match SipMessage::try_from(output.datagrams[0].bytes.as_slice())? {
            SipMessage::Request(request) => request,
            SipMessage::Response(_) => return Err(SipError::InvalidPacket),
        };
        assert_eq!(
            invite.contact_header()?.value(),
            format!("<sip:rusterisk@{local}>")
        );
        assert_eq!(
            invite.top_via_header()?.typed()?.sent_by().to_string(),
            local
        );
        assert_eq!(
            invite
                .from_header()?
                .typed()?
                .uri
                .host_with_port
                .to_string(),
            host
        );
    }
    Ok(())
}

#[test]
fn a_datagram_listener_refuses_a_stream_identity() -> Result<(), SipError> {
    let mut engine = Engine::new(listening_on("0.0.0.0:5060", "192.0.2.20:5061")?, [7; 32]);
    assert!(matches!(
        engine.receive_at(
            b"",
            "192.0.2.20:5061".parse()?,
            Some(StreamFlowId::new(1)?),
            None,
            0,
        ),
        Err(SipError::Unsupported)
    ));
    Ok(())
}

const SERVER: &str = "sip:101@192.0.2.15:5060";
const PHONE: &str = "192.0.2.20:5061";

fn request(method: &str, sequence: u32, to: &str, authorization: &str, body: &str) -> String {
    format!("{method} {SERVER} SIP/2.0\r\nVia: SIP/2.0/UDP {PHONE};branch=z9hG4bK-reach-{method}-{sequence};rport\r\nFrom: <sip:phone@192.0.2.15>;tag=caller\r\nTo: {to}\r\nCall-ID: reachable-address\r\nCSeq: {sequence} {method}\r\nContact: <sip:phone@{PHONE}>\r\nMax-Forwards: 70\r\n{authorization}Content-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}

fn response(output: &Output) -> Result<Response, SipError> {
    let packet = output.datagrams.first().ok_or(SipError::InvalidPacket)?;
    match SipMessage::try_from(packet.bytes.as_slice())? {
        SipMessage::Response(response) => Ok(response),
        SipMessage::Request(_) => Err(SipError::InvalidPacket),
    }
}

fn hash(source: &str) -> String {
    Md5::digest(source.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn authenticated_invite(engine: &mut Engine) -> Result<String, SipError> {
    let to = format!("<{SERVER}>");
    let body = "v=0\r\no=- 1 1 IN IP4 192.0.2.20\r\ns=call\r\nc=IN IP4 192.0.2.20\r\nt=0 0\r\nm=audio 10002 RTP/AVP 0\r\n";
    let first = request("INVITE", 1, &to, "", body);
    let rejected =
        response(&engine.receive_at(first.as_bytes(), PHONE.parse()?, None, None, 0)?)?;
    assert_eq!(rejected.status_code.code(), 401);
    let challenge = WwwAuthenticate::parse(
        rejected
            .www_authenticate_header()
            .ok_or(SipError::InvalidPacket)?
            .value(),
    )?;
    let a1 = hash(&format!("phone:{}:password", challenge.realm));
    let a2 = hash(&format!("INVITE:{SERVER}"));
    let digest = hash(&format!(
        "{a1}:{}:00000001:reach:auth:{a2}",
        challenge.nonce
    ));
    let authorization = format!("Authorization: Digest username=\"phone\", realm=\"{}\", nonce=\"{}\", uri=\"{SERVER}\", response=\"{digest}\", algorithm=MD5, qop=auth, cnonce=\"reach\", nc=00000001\r\n", challenge.realm, challenge.nonce);
    Ok(request("INVITE", 2, &to, &authorization, body))
}

#[test]
fn a_call_without_a_reachable_address_receives_a_server_error() -> Result<(), SipError> {
    let mut engine = Engine::new(listening_on("0.0.0.0:5060", PHONE)?, [7; 32]);
    let invite = authenticated_invite(&mut engine)?;
    for now in [1, 2] {
        let refused = engine.receive_at(invite.as_bytes(), PHONE.parse()?, None, None, now)?;
        assert_eq!(response(&refused)?.status_code.code(), 500);
        assert!(refused.events.is_empty());
    }
    Ok(())
}

#[test]
fn an_established_call_ends_while_the_reachable_address_is_unknown() -> Result<(), SipError> {
    let mut engine = Engine::new(listening_on("0.0.0.0:5060", PHONE)?, [7; 32]);
    let invite = authenticated_invite(&mut engine)?;
    let local = ReachableAddress::new("192.0.2.15:5060".parse()?)?;
    let admitted = engine.receive_at(invite.as_bytes(), PHONE.parse()?, None, Some(local), 1)?;
    let [SipEvent::Incoming { id, .. }] = &admitted.events[..] else {
        return Err(SipError::InvalidPacket);
    };
    let answered = response(&engine.answer(id, 1, "192.0.2.15:10000".parse()?, 2)?)?;
    assert_eq!(
        answered.contact_header()?.value(),
        "<sip:rusterisk@192.0.2.15:5060>"
    );
    let to = answered.to_header()?.value();
    let ack = request("ACK", 2, to, "", "");
    engine.receive_at(ack.as_bytes(), PHONE.parse()?, None, None, 3)?;
    let bye = request("BYE", 3, to, "", "");
    let ended = engine.receive_at(bye.as_bytes(), PHONE.parse()?, None, None, 4)?;
    assert_eq!(response(&ended)?.status_code.code(), 200);
    assert!(matches!(&ended.events[..], [SipEvent::Ended { id: ended, .. }] if ended == id));
    Ok(())
}
