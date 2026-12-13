use rusterisk_config::{Config, ConfigError};

fn browser(origin: &str) -> Result<Config, ConfigError> {
    Config::from_toml(&format!(
        "origins=['{origin}']\n[extensions.101]\nwebrtc=true\npassword='sample'"
    ))
}

#[test]
fn bundled_configuration_uses_the_loopback_address_and_two_phone_accounts(
) -> Result<(), ConfigError> {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
    let config = Config::load(&directory)?;
    assert!(config.transports[0].bind.ip().is_loopback());
    assert!(config.users.is_empty());
    for (number, name) in [("101", "alice"), ("102", "bob")] {
        let endpoint = config
            .endpoints
            .iter()
            .find(|endpoint| endpoint.name == number);
        assert!(endpoint.is_some());
        assert!(config.auth.iter().any(|auth| auth.username == name));
    }
    Ok(())
}

#[test]
fn accepts_canonical_secure_and_loopback_origins() -> Result<(), ConfigError> {
    for origin in [
        "https://phone.example",
        "https://phone.example:8443",
        "http://localhost:8088",
        "http://127.0.0.2:8088",
        "http://[::1]:8088",
    ] {
        let config = browser(origin)?;
        assert_eq!(config.origins, [origin], "{origin}");
    }
    Ok(())
}

#[test]
fn rejects_noncanonical_origins_and_misleading_loopback_names() {
    for origin in [
        "http://localhost.evil.example",
        "http://127.0.0.1.evil.example",
        "http://localhost@evil.example",
        "https://user@phone.example",
        "https://phone.example/path",
        "https://phone.example/",
        "https://phone.example?query",
        "https://phone.example#fragment",
        "https://phone.example:443",
        "https://PHONE.example",
        "https://*.example",
        "http://phone.example",
        "https://",
        "null",
    ] {
        let result = browser(origin);
        assert!(
            matches!(result, Err(ConfigError { line: 1, .. })),
            "{origin}: {result:?}"
        );
    }
}

#[test]
fn duplicate_tables_and_oversized_files_are_invalid() {
    let phone = "[extensions.101]\npassword='sample'\n";
    assert!(matches!(
        Config::from_toml(&phone.repeat(2)),
        Err(ConfigError { line: 3, .. })
    ));
    let long = format!("{phone}#{}", "x".repeat(1024 * 1024));
    assert!(matches!(Config::from_toml(&long),Err(error) if error.reason.contains("1 MiB")));
}

#[test]
fn quoted_passwords_and_addresses_keep_literal_punctuation() -> Result<(), ConfigError> {
    let config = Config::from_toml(
        r#"
[extensions.101]
password='keep;#both' # phone credential
[trunks.provider]
username='account'
password='line'
contact='sip:account@provider.example;transport=udp'
"#,
    )?;
    assert_eq!(config.auth[0].password.expose(), "keep;#both");
    assert!(!format!("{config:?}").contains("keep;#both"));
    assert_eq!(
        config.aors[1].contact.as_deref(),
        Some("sip:account@provider.example;transport=udp")
    );
    Ok(())
}

#[test]
fn legacy_settings_and_commands_are_unknown_in_phone_configuration() {
    for unsupported in [
        "[general]\nbindaddr='127.0.0.1'",
        "exten => 100,1,Answer()",
        "same => n,Hangup()",
        "[endpoint]\ntype='endpoint'",
        "[websocket_client]\nuri='ws://127.0.0.1/media'",
    ] {
        let result = Config::from_toml(&format!(
            "[extensions.101]\npassword='phone'\n{unsupported}"
        ));
        assert!(
            matches!(result,Err(error) if error.file=="rusterisk.toml" && error.line==3),
            "{unsupported}"
        );
    }
}
