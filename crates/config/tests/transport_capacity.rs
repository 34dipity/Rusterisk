use rusterisk_config::{Config, ConfigError, MAX_TRANSPORTS};

#[test]
fn runtime_checks_listener_capacity_before_opening_sockets() -> Result<(), ConfigError> {
    let mut config = Config::from_toml("[extensions.101]\npassword='local'")?;
    let mut template = config.transports[0].clone();
    template.bind.set_port(0);
    for index in 1..MAX_TRANSPORTS {
        template.name = format!("transport-{index}");
        config.transports.push(template.clone());
    }
    config.validate_runtime()?;
    template.name = "overflow".into();
    config.transports.push(template);
    assert!(matches!(config.validate_runtime(), Err(error) if error.reason.contains("capacity")));
    Ok(())
}
