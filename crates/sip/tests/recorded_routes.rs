pub mod profiles;
use md5::Md5;
use rsipstack::sip::{headers::typed::WwwAuthenticate, Method, Request, SipMessage};
use rusterisk_config::Protocol;
use rusterisk_sip::{Datagram, Engine, Outbound, Output, SipError, SipEvent};
use sha2::Digest;

const SERVER: &str = "sip:101@192.0.2.15:5060";
const PROXY: &str = "192.0.2.9:5070";
const PHONE: &str = "sip:phone@198.51.100.20:5061";
const OFFER: &str = "v=0\r\no=- 1 1 IN IP4 198.51.100.20\r\ns=call\r\nc=IN IP4 198.51.100.20\r\nt=0 0\r\nm=audio 10002 RTP/AVP 0\r\n";
const RECORDED: &str = "Record-Route: <sip:192.0.2.9:5070;lr;call=a%2Cb>, \"Edge, west\" <sip:edge.example;lr=on>;x=1\r\nrecord-route: <sip:core.example:5080;transport=udp;lr>\r\n";
const ROUTES: [&str; 3] = [
    "<sip:192.0.2.9:5070;lr;call=a%2Cb>",
    "\"Edge, west\" <sip:edge.example;lr=on>;x=1",
    "<sip:core.example:5080;transport=udp;lr>",
];

fn engine() -> Result<Engine, SipError> {
    let mut config = profiles::phone("phone", "auth", "dynamic", "phone", "password")?;
    profiles::transport(&mut config, "signaling", Protocol::Udp);
    config.transports[0].bind = "192.0.2.15:5060".parse()?;
    config.aors[0].contact = Some(format!("sip:phone@{PROXY}"));
    Ok(Engine::new(config, [7; 32]))
}

fn text(packet: &Datagram) -> Result<&str, SipError> {
    Ok(std::str::from_utf8(&packet.bytes)?)
}

fn first(output: &Output) -> Result<&Datagram, SipError> {
    output.datagrams.first().ok_or(SipError::InvalidPacket)
}

fn values<'a>(message: &'a str, name: &str) -> Vec<&'a str> {
    message
        .split("\r\n\r\n")
        .next()
        .into_iter()
        .flat_map(str::lines)
        .filter_map(|line| line.split_once(": "))
        .filter(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
        .collect()
}

fn parsed(packet: &Datagram) -> Result<Request, SipError> {
    match SipMessage::try_from(packet.bytes.as_slice())? {
        SipMessage::Request(request) => Ok(request),
        SipMessage::Response(_) => Err(SipError::InvalidPacket),
    }
}

fn hash(source: &str) -> String {
    Md5::digest(source.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn incoming(method: &str, sequence: u32, to: &str, extra: &str, body: &str) -> String {
    format!("{method} {SERVER} SIP/2.0\r\nVia: SIP/2.0/UDP {PROXY};branch=z9hG4bK-route-{method}-{sequence};rport\r\nFrom: <sip:phone@example.org>;tag=caller\r\nTo: {to}\r\nCall-ID: recorded-route\r\nCSeq: {sequence} {method}\r\nContact: <{PHONE}>\r\nMax-Forwards: 69\r\n{extra}Content-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}

fn invited(engine: &mut Engine, recorded: &str) -> Result<Output, SipError> {
    let to = format!("<{SERVER}>");
    let challenged = engine.receive(
        incoming("INVITE", 1, &to, recorded, OFFER).as_bytes(),
        PROXY.parse()?,
        0,
    )?;
    let challenged = text(first(&challenged)?)?;
    assert!(values(challenged, "Record-Route").is_empty());
    let challenge = WwwAuthenticate::parse(
        values(challenged, "WWW-Authenticate")
            .first()
            .ok_or(SipError::InvalidPacket)?,
    )?;
    let a1 = hash(&format!("phone:{}:password", challenge.realm));
    let a2 = hash(&format!("INVITE:{SERVER}"));
    let digest = hash(&format!(
        "{a1}:{}:00000001:route:auth:{a2}",
        challenge.nonce
    ));
    let extra = format!("{recorded}Authorization: Digest username=\"phone\", realm=\"{}\", nonce=\"{}\", uri=\"{SERVER}\", response=\"{digest}\", algorithm=MD5, qop=auth, cnonce=\"route\", nc=00000001\r\n", challenge.realm, challenge.nonce);
    engine.receive(
        incoming("INVITE", 2, &to, &extra, OFFER).as_bytes(),
        PROXY.parse()?,
        1,
    )
}

fn admitted(output: &Output) -> Result<String, SipError> {
    match output.events.as_slice() {
        [SipEvent::Incoming { id, .. }] => Ok(id.clone()),
        _ => Err(SipError::InvalidPacket),
    }
}

#[test]
fn an_answer_and_later_requests_repeat_the_recorded_route() -> Result<(), SipError> {
    let mut engine = engine()?;
    let id = admitted(&invited(&mut engine, RECORDED)?)?;
    let local = "192.0.2.15:10000".parse()?;
    let ringing = engine.ring(&id)?;
    let progress = engine.progress(&id, 1, local, 2)?;
    let answered = engine.answer(&id, 1, local, 3)?;
    for (reply, code) in [(&ringing, "180"), (&progress, "183"), (&answered, "200")] {
        let reply = text(first(reply)?)?;
        assert!(reply.starts_with(&format!("SIP/2.0 {code} ")));
        assert_eq!(
            values(reply, "Record-Route").join(", "),
            ROUTES.join(", "),
            "{code}"
        );
    }
    let to = values(text(first(&answered)?)?, "To")[0].to_owned();
    let peer = PROXY.parse()?;
    engine.receive(incoming("ACK", 2, &to, "", "").as_bytes(), peer, 4)?;

    let moved = "Record-Route: <sip:192.0.2.99;lr>\r\n";
    let held = OFFER.replace("o=- 1 1", "o=- 1 2") + "a=sendonly\r\n";
    let refreshed = engine.receive(incoming("INVITE", 3, &to, moved, &held).as_bytes(), peer, 5)?;
    assert!(text(first(&refreshed)?)?.starts_with("SIP/2.0 200 "));
    engine.receive(incoming("ACK", 3, &to, "", "").as_bytes(), peer, 6)?;

    let ended = engine.cancel(&id, 1, 7)?;
    let bye = first(&ended)?;
    assert_eq!(bye.peer, peer);
    let request = parsed(bye)?;
    assert_eq!(request.method, Method::Bye);
    assert_eq!(request.uri.to_string(), PHONE);
    assert_eq!(values(text(bye)?, "Route").join(", "), ROUTES.join(", "));
    Ok(())
}

#[test]
fn a_call_without_a_proxy_names_no_route() -> Result<(), SipError> {
    let mut engine = engine()?;
    let id = admitted(&invited(&mut engine, "")?)?;
    let answered = engine.answer(&id, 1, "192.0.2.15:10000".parse()?, 2)?;
    let bye = engine.cancel(&id, 1, 3)?;
    for output in [&answered, &bye] {
        let message = text(first(output)?)?;
        assert!(values(message, "Record-Route").is_empty());
        assert!(values(message, "Route").is_empty());
    }
    Ok(())
}

#[test]
fn an_unusable_recorded_route_is_refused_before_a_phone_rings() -> Result<(), SipError> {
    let many = "Record-Route: <sip:edge.example;lr>\r\n".repeat(33);
    let long = format!("Record-Route: <sip:{}.example;lr>\r\n", "a".repeat(2048));
    for (code, recorded) in [
        (400, "Record-Route: <sip:strict.example>\r\n"),
        (400, "Record-Route: sip:edge.example;lr\r\n"),
        (400, "Record-Route: <sip:edge.example;lr\r\n"),
        (400, "Record-Route: <sip:edge.example;lr>,\r\n"),
        (400, "Record-Route: <tel:+15551200;lr>\r\n"),
        (400, "Record-Route: *\r\n"),
        (503, many.as_str()),
        (503, long.as_str()),
    ] {
        let refused = engine()?.receive(
            incoming("INVITE", 1, &format!("<{SERVER}>"), recorded, OFFER).as_bytes(),
            PROXY.parse()?,
            0,
        )?;
        assert!(refused.events.is_empty(), "{recorded}");
        let reply = text(first(&refused)?)?;
        assert!(
            reply.starts_with(&format!("SIP/2.0 {code} ")),
            "{recorded}{reply}"
        );
    }
    let most = "Record-Route: <sip:edge.example;lr>\r\n".repeat(32);
    admitted(&invited(&mut engine()?, &most)?)?;
    Ok(())
}

fn outgoing(engine: &mut Engine) -> Result<String, SipError> {
    let output = engine.originate(
        Outbound {
            id: "outgoing".into(),
            generation: 7,
            endpoint: "phone".into(),
            caller: "100".into(),
            local_rtp: "192.0.2.15:10000".parse()?,
        },
        0,
    )?;
    Ok(text(first(&output)?)?.to_owned())
}

fn reply(invite: &str, code: u16, tag: &str, recorded: &str) -> String {
    let header = |name| values(invite, name).join("");
    let body = if code < 300 { OFFER } else { "" };
    format!("SIP/2.0 {code} Reply\r\nVia: {}\r\nFrom: {}\r\nTo: {};tag={tag}\r\nCall-ID: {}\r\nCSeq: {}\r\nContact: <{PHONE}>\r\n{recorded}Content-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{body}", header("Via"), header("From"), header("To"), header("Call-ID"), header("CSeq"), body.len())
}

#[test]
fn a_call_to_a_phone_follows_the_route_in_reverse() -> Result<(), SipError> {
    let reversed = [ROUTES[2], ROUTES[1], ROUTES[0]].join(", ");
    let peer = PROXY.parse()?;
    let mut engine = engine()?;
    let invite = outgoing(&mut engine)?;
    assert!(values(&invite, "Route").is_empty());
    let answer = reply(&invite, 200, "callee", RECORDED);
    for now in [1, 2] {
        let acknowledged = engine.receive(answer.as_bytes(), peer, now)?;
        let ack = first(&acknowledged)?;
        assert_eq!(ack.peer, peer);
        assert_eq!(parsed(ack)?.method, Method::Ack);
        assert_eq!(parsed(ack)?.uri.to_string(), PHONE);
        assert_eq!(values(text(ack)?, "Route").join(", "), reversed);
    }

    let other = "Record-Route: <sip:fork.example;lr>\r\n";
    let fork = engine.receive(reply(&invite, 200, "other", other).as_bytes(), peer, 3)?;
    assert_eq!(fork.datagrams.len(), 2);
    for request in &fork.datagrams {
        assert_eq!(values(text(request)?, "Route"), ["<sip:fork.example;lr>"]);
    }

    let ended = engine.cancel("outgoing", 7, 4)?;
    let bye = first(&ended)?;
    assert_eq!(parsed(bye)?.method, Method::Bye);
    assert_eq!(values(text(bye)?, "Route").join(", "), reversed);
    Ok(())
}

#[test]
fn a_failed_or_cancelled_call_names_no_route() -> Result<(), SipError> {
    let peer = PROXY.parse()?;
    let mut busy = engine()?;
    let invite = outgoing(&mut busy)?;
    let acknowledged = busy.receive(reply(&invite, 486, "callee", RECORDED).as_bytes(), peer, 1)?;
    let ack = first(&acknowledged)?;
    assert_eq!(parsed(ack)?.method, Method::Ack);
    assert!(values(text(ack)?, "Route").is_empty());

    let mut ringing = engine()?;
    let invite = outgoing(&mut ringing)?;
    let early = reply(&invite, 180, "callee", RECORDED);
    ringing.receive(early.as_bytes(), peer, 1)?;
    let cancelled = ringing.cancel("outgoing", 7, 2)?;
    let cancel = first(&cancelled)?;
    assert_eq!(parsed(cancel)?.method, Method::Cancel);
    assert!(values(text(cancel)?, "Route").is_empty());
    Ok(())
}

#[test]
fn an_answer_with_an_unusable_route_ends_the_call() -> Result<(), SipError> {
    let mut engine = engine()?;
    let invite = outgoing(&mut engine)?;
    let strict = "Record-Route: <sip:strict.example>\r\n";
    let refused = engine.receive(
        reply(&invite, 200, "callee", strict).as_bytes(),
        PROXY.parse()?,
        1,
    )?;
    assert!(matches!(
        refused.events.as_slice(),
        [SipEvent::Ended { generation: 7, .. }]
    ));
    assert!(engine.active_session("outgoing", 7).is_none());
    Ok(())
}
