use rsipstack::sip::{
    headers::{
        auth::{Algorithm, AuthQop},
        typed::WwwAuthenticate,
    },
    services::DigestGenerator,
    HeadersExt, Method, SipMessage, Uri,
};
use rusterisk_config::Config;
use rusterisk_sip::{Destination, Engine, Outbound, SipError};
use std::net::SocketAddr;

const OFFICE: &str = r#"
[extensions.101]
password = "desk-pass"
[trunks.gateway]
username = "line"
password = "line-pass"
[trunks.provider]
username = "account"
password = "account-pass"
contact = "sip:account@127.0.0.1:5070"
"#;

fn engine() -> Result<Engine, SipError> {
    let config = Config::from_toml(OFFICE).map_err(|_| SipError::InvalidPacket)?;
    Ok(Engine::new(config, [7; 32]))
}

fn register(
    engine: &mut Engine,
    (username, password): (&str, &str),
    address: &str,
    peer: &str,
    now: u64,
) -> Result<u16, SipError> {
    let uri = Uri::try_from("sip:localhost")?;
    let peer: SocketAddr = peer.parse()?;
    let packet = |sequence: u32, authorization: &str| {
        format!("REGISTER {uri} SIP/2.0\r\nVia: SIP/2.0/UDP {peer};branch=z9hG4bK-{username}-{address}-{now}-{sequence};rport\r\nFrom: <sip:{address}@localhost>;tag=line\r\nTo: <sip:{address}@localhost>\r\nCall-ID: {username}-{address}-{now}\r\nCSeq: {sequence} REGISTER\r\nContact: <sip:{address}@{peer}>\r\nExpires: 60\r\nMax-Forwards: 70\r\n{authorization}Content-Length: 0\r\n\r\n")
    };
    let status = |bytes: &[u8]| match SipMessage::try_from(bytes)? {
        SipMessage::Response(response) => Ok(response),
        SipMessage::Request(_) => Err(SipError::InvalidPacket),
    };
    let challenged = engine.receive(packet(1, "").as_bytes(), peer, now)?;
    let challenged = status(&challenged.datagrams[0].bytes)?;
    let challenge = WwwAuthenticate::parse(
        challenged
            .www_authenticate_header()
            .ok_or(SipError::InvalidPacket)?
            .value(),
    )?;
    let qop = AuthQop::Auth {
        cnonce: "line".into(),
        nc: 1,
    };
    let digest = DigestGenerator {
        username,
        password,
        nonce: &challenge.nonce,
        uri: &uri,
        realm: &challenge.realm,
        method: &Method::Register,
        qop: Some(&qop),
        algorithm: Algorithm::Md5,
    }
    .compute();
    let authorization = format!("Authorization: Digest username=\"{username}\", realm=\"{}\", nonce=\"{}\", uri=\"{uri}\", response=\"{digest}\", algorithm=MD5, qop=auth, cnonce=\"line\", nc=00000001\r\n", challenge.realm, challenge.nonce);
    let output = engine.receive(packet(2, &authorization).as_bytes(), peer, now + 1)?;
    Ok(status(&output.datagrams[0].bytes)?.status_code.code())
}

fn dial(engine: &mut Engine, id: &str, now: u64) -> Result<(SocketAddr, Uri), SipError> {
    let output = engine.originate(
        Outbound {
            id: id.into(),
            generation: now,
            endpoint: "5551200@gateway".into(),
            caller: "101".into(),
            local_rtp: "127.0.0.1:10000".parse()?,
        },
        now,
    )?;
    let packet = &output.datagrams[0];
    match SipMessage::try_from(packet.bytes.as_slice())? {
        SipMessage::Request(request) => Ok((packet.peer, request.uri)),
        SipMessage::Response(_) => Err(SipError::InvalidPacket),
    }
}

#[test]
fn an_outside_call_follows_the_latest_address_of_its_gateway() -> Result<(), SipError> {
    let mut engine = engine()?;
    assert!(engine.destination("gateway", 0).is_err());
    assert!(dial(&mut engine, "early", 1).is_err());
    for (now, peer) in [(10, "127.0.0.1:5080"), (20, "127.0.0.2:5082")] {
        let code = register(&mut engine, ("line", "line-pass"), "line", peer, now)?;
        assert_eq!(code, 200);
        assert_eq!(
            dial(&mut engine, &format!("call-{now}"), now + 2)?,
            (
                peer.parse()?,
                Uri::try_from(format!("sip:5551200@{peer}").as_str())?
            )
        );
    }
    engine.tick(60_021)?;
    assert!(engine.destination("gateway", 60_021).is_err());
    assert!(dial(&mut engine, "late", 60_022).is_err());
    assert!(matches!(
        engine.destination("provider", 60_022)?,
        Destination::Static(_)
    ));
    Ok(())
}

#[test]
fn a_call_to_an_unregistered_gateway_names_the_missing_registration() -> Result<(), SipError> {
    let mut engine = engine()?;
    let missing = || "The endpoint has no registration".to_owned();
    let found = engine.destination("gateway", 0);
    assert_eq!(found.map_err(|error| error.to_string()), Err(missing()));
    let dialed = dial(&mut engine, "early", 1);
    assert_eq!(dialed.map_err(|error| error.to_string()), Err(missing()));
    Ok(())
}

#[test]
fn each_registration_address_accepts_only_its_own_login() -> Result<(), SipError> {
    let mut engine = engine()?;
    for (now, login, address) in [
        (10, ("101", "desk-pass"), "line"),
        (20, ("line", "line-pass"), "101"),
        (30, ("account", "account-pass"), "line"),
        (40, ("account", "account-pass"), "trunk.provider"),
        (50, ("line", "line-pass"), "trunk.gateway"),
    ] {
        let code = register(&mut engine, login, address, "127.0.0.1:5080", now)?;
        assert!(matches!(code, 403 | 404), "{login:?} {address}: {code}");
    }
    assert!(engine.destination("gateway", 60).is_err());
    assert!(engine.destination("101", 60).is_err());
    Ok(())
}
