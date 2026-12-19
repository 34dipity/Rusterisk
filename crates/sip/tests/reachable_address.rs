pub mod profiles;
use rsipstack::sip::{headers::untyped::ToTypedHeader, HeadersExt, SipMessage};
use rusterisk_config::{Config, Protocol};
use rusterisk_sip::{Engine, Outbound, OutboundProfile, ReachableAddress, SipError, StreamFlowId};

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
            ReachableAddress::new("192.0.2.15:5060".parse()?)?,
            0,
        ),
        Err(SipError::Unsupported)
    ));
    Ok(())
}
