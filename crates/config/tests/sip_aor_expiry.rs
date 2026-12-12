use rusterisk_config::{Config, ConfigError};

#[test]
fn extensions_set_registration_expiration_in_seconds() -> Result<(), ConfigError> {
    let mut config = Config::from_toml("[extensions.101]\npassword='local'")?;
    let address = &mut config.aors[0];
    assert_eq!(address.minimum_expiration, 60);
    assert_eq!(address.default_expiration, 3600);
    assert_eq!(address.maximum_expiration, 7200);
    address.default_expiration = u32::MAX;
    config.validate_runtime()?;
    config.aors[0].minimum_expiration = 7201;
    assert!(config.validate_runtime().is_err());
    Ok(())
}
