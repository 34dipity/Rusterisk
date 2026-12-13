use rusterisk_config::{Config, ConfigError};

#[test]
fn each_phone_can_share_a_number_across_its_own_signaling_objects() -> Result<(), ConfigError> {
    let config = Config::from_toml("[extensions.101]\npassword='phone'")?;
    assert_eq!(config.endpoints[0].name, "101");
    assert_eq!(config.auth[0].name, config.endpoints[0].name);
    assert_eq!(config.aors[0].name, config.endpoints[0].name);
    config.validate_runtime()
}

#[test]
fn two_extensions_cannot_share_a_login_or_registration_address() {
    for setting in ["username", "aor"] {
        let source = format!(
            "[extensions.101]\npassword='one'\n[extensions.102]\npassword='two'\n{setting}='101'"
        );
        assert!(
            matches!(Config::from_toml(&source), Err(error) if error.line==5 && error.reason.contains("duplicate"))
        );
    }
}
