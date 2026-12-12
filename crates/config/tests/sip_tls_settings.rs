use rusterisk_config::{Config, ConfigError, Protocol, TlsFiles};

#[test]
fn only_tls_transports_accept_an_optional_certificate_authority_list() -> Result<(), ConfigError> {
    let mut config = Config::from_toml("[extensions.101]\npassword='sample'")?;
    config.transports[0].tls = Some(TlsFiles {
        certificate: "local.pem".into(),
        private_key: "key.pem".into(),
    });
    assert!(config.validate_runtime().is_err());
    config.transports[0].protocol = Protocol::Tls;
    config.validate_runtime()?;
    config.transports[0].ca_list_file = Some("roots.pem".into());
    config.validate_runtime()?;
    config.transports[0].tls = None;
    for protocol in [Protocol::Udp, Protocol::Tcp] {
        config.transports[0].protocol = protocol;
        assert!(config.validate_runtime().is_err());
    }
    Ok(())
}
