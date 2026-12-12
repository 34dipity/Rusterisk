use rusterisk_config::{Config, ConfigError, Protocol, Reload};

fn browser(settings: &str) -> Result<Config, ConfigError> {
    Config::from_toml(&format!(
        "{settings}\n[extensions.101]\npassword='phone'\nwebrtc=true\n"
    ))
}

#[test]
fn a_browser_phone_uses_the_http_listener_and_its_encryption() -> Result<(), ConfigError> {
    for (settings, protocol) in [
        ("http='127.0.0.1:8088'", Protocol::Ws),
        (
            "http='[::1]:8089'\n[https]\ncertificate='http.pem'\nprivate_key='key.pem'",
            Protocol::Wss,
        ),
    ] {
        let config = browser(settings)?;
        assert_eq!(config.transports.len(), 1);
        assert_eq!(config.transports[0].protocol, protocol);
        assert_eq!(config.transports[0].bind, config.http.bind);
        assert!(config.transports[0].tls.is_none());
        let mut conflicting = config.clone();
        conflicting.transports[0].protocol = if protocol == Protocol::Ws {
            Protocol::Wss
        } else {
            Protocol::Ws
        };
        assert!(conflicting.validate_runtime().is_err());
        let mut duplicate = config.transports[0].clone();
        duplicate.name = "duplicate".into();
        let mut ambiguous = config;
        ambiguous.transports.push(duplicate);
        assert!(ambiguous.validate_runtime().is_err());
    }
    Ok(())
}

#[test]
fn websocket_origin_policy_replacement_preserves_listener_identity() -> Result<(), ConfigError> {
    let current = browser("origins=['https://browser.example']")?;
    let replacement = browser("origins=['https://replacement.example']")?;
    assert_eq!(current.reload(&replacement), Reload::Apply);
    assert_ne!(current.origins, replacement.origins);
    Ok(())
}
