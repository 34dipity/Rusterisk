use rusterisk_config::Codec;
use rusterisk_sip::{Engine, Outbound, SipError, WebRtcDescription};

#[path = "support/webrtc.rs"]
mod descriptions;
pub mod profiles;

fn engine(webrtc: bool) -> Result<Engine, SipError> {
    let mut config = profiles::phone("phone", "auth", "aor", "phone", "test-password")?;
    config.aors[0].contact = Some("sip:phone@127.0.0.1:5061".into());
    config.endpoints[0].codecs.push(Codec::Opus);
    config.endpoints[0].webrtc = webrtc;
    Ok(Engine::new(config, [23; 32]))
}

fn outbound(id: String, generation: u64, caller: &str) -> Result<Outbound, SipError> {
    Ok(Outbound {
        id,
        generation,
        endpoint: "phone".into(),
        caller: caller.into(),
        local_rtp: "127.0.0.1:10000".parse()?,
    })
}

#[test]
fn an_outgoing_call_limits_its_identifier_and_caller() -> Result<(), SipError> {
    let digits = "1".repeat(129);
    for (id, caller, accepted) in [
        ("call", "", true),
        ("call", "aZ0+*-#._", true),
        ("call", "a b", false),
        ("call", "a>b", false),
        ("call", &digits[..128], true),
        ("call", &digits, false),
        ("", "100", false),
        (&digits[..128], "100", true),
        (&digits, "100", false),
    ] {
        let sent = engine(false)?.originate(outbound(id.into(), 1, caller)?, 0);
        assert_eq!(sent.is_ok(), accepted, "{id} {caller}");
        assert!(matches!(sent, Ok(_) | Err(SipError::Capacity)));
    }
    Ok(())
}

#[test]
fn one_listener_keeps_at_most_64_different_outgoing_calls() -> Result<(), SipError> {
    let mut engine = engine(false)?;
    for (id, generation) in [("first", 1), ("first", 2), ("second", 1)] {
        engine.originate(outbound(id.into(), generation, "100")?, 0)?;
    }
    let repeated = engine.originate(outbound("first".into(), 1, "100")?, 0);
    assert!(matches!(repeated, Err(SipError::InvalidPacket)));
    for call in 3..64 {
        engine.originate(outbound(format!("call-{call}"), 1, "100")?, 0)?;
    }
    let refused = engine.originate(outbound("last".into(), 1, "100")?, 0);
    assert!(matches!(refused, Err(SipError::Capacity)));
    Ok(())
}

#[test]
fn a_browser_call_sends_its_description_to_the_resolved_address() -> Result<(), SipError> {
    let description = WebRtcDescription::parse(&descriptions::offer())?;
    let peer = "127.0.0.2:40999".parse()?;
    let call = outbound("browser".into(), 1, "100")?;
    let output = engine(true)?.originate_to_with_sdp(call, peer, &description, 0)?;
    let packet = output.datagrams.first().ok_or(SipError::InvalidPacket)?;
    assert_eq!(packet.peer, peer);
    assert!(packet.bytes.ends_with(description.as_str().as_bytes()));
    Ok(())
}
