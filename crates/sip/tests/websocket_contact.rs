pub mod profiles;
use rusterisk_config::Protocol;
use rusterisk_sip::{Engine, Outbound, SipError};

#[test]
fn websocket_contacts_preserve_sip_targets_and_the_registered_ws_parameter() -> Result<(), SipError>
{
    for (protocol, token) in [(Protocol::Ws, "ws"), (Protocol::Wss, "wss")] {
        let mut config = profiles::phone("phone", "auth", "aor", "phone", "test")?;
        profiles::transport(&mut config, "browser", protocol);
        config.aors[0].contact = Some("sip:phone@127.0.0.1:5061".into());
        let address = config.http.bind;
        let mut engine = Engine::new(config, [7; 32]).with_transport(protocol);
        let output = engine.originate(
            Outbound {
                id: "browser-call".into(),
                generation: 1,
                endpoint: "phone".into(),
                caller: "100".into(),
                local_rtp: "127.0.0.1:10000".parse()?,
            },
            0,
        )?;
        let wire = std::str::from_utf8(&output.datagrams[0].bytes)?;
        assert!(wire.contains(&format!("Via: SIP/2.0/{} ", token.to_ascii_uppercase())));
        assert!(
            wire.contains(&format!(
                "Contact: <sip:rusterisk@{address};transport=ws>\r\n"
            )),
            "{wire}"
        );
    }
    Ok(())
}
