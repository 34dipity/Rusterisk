use rusterisk_config::{Config, ConfigError, Protocol};
use std::net::{IpAddr, SocketAddr};

const PHONES: &str = r#"
[extensions.101]
password = "sample-a"
[extensions.102]
password = "sample-b"
webrtc = true
"#;

const ENCRYPTED: &str = r#"
http = "192.0.2.20:8443"
[https]
certificate = "certificate.pem"
private_key = "private-key.pem"
"#;

fn media(top: &str) -> Result<[Option<IpAddr>; 2], ConfigError> {
    let config = Config::from_toml(&format!("{top}{PHONES}"))?;
    let address = |browser: bool| {
        config
            .transports
            .iter()
            .find(|transport| matches!(transport.protocol, Protocol::Udp) != browser)
            .and_then(|transport| transport.external_media_address)
    };
    Ok([address(false), address(true)])
}

#[test]
fn a_browser_behind_a_local_proxy_uses_the_address_of_the_phones() -> Result<(), ConfigError> {
    for address in [
        IpAddr::from([192, 0, 2, 10]),
        IpAddr::from([0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x10]),
    ] {
        let sip = SocketAddr::new(address, 5060);
        assert_eq!(media(&format!("sip = \"{sip}\"\n"))?, [None, Some(address)]);
    }
    Ok(())
}

#[test]
fn a_browser_keeps_the_web_address_without_a_specific_phone_address() -> Result<(), ConfigError> {
    for top in [
        "",
        "sip = \"127.0.0.1:5070\"\n",
        "sip = \"0.0.0.0:5060\"\n",
        "sip = \"[::]:5060\"\n",
    ] {
        assert_eq!(media(top)?, [None, None], "{top}");
    }
    Ok(())
}

#[test]
fn a_browser_keeps_an_encrypted_web_address_outside_loopback() -> Result<(), ConfigError> {
    assert_eq!(
        media(&format!("sip = \"192.0.2.10:5060\"{ENCRYPTED}"))?,
        [None, None]
    );
    Ok(())
}
