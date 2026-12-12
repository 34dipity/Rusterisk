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
