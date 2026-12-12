use rusterisk_config::{Codec, Config, ConfigError, Dtmf, Protocol};

#[test]
fn browser_example_configuration_keeps_services_local_and_matches_registered_addresses_to_aors(
) -> Result<(), ConfigError> {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/browser/config");
    let config = Config::load(&root)?;
    assert!(config.http.bind.ip().is_loopback());
    assert_eq!(config.http.bind.port(), 8088);
    assert_eq!(config.origins, ["http://127.0.0.1:3000"]);
    assert_eq!(config.transports.len(), 1);
    assert_eq!(config.transports[0].protocol, Protocol::Ws);
    assert!(config.transports[0].bind.ip().is_loopback());
    assert!(config.users.is_empty());
    let routes = config.phone_routes().ok_or(ConfigError {
        file: "rusterisk.toml".into(),
        line: 1,
        reason: "Missing number routes".into(),
    })?;
    for (number, name) in [("101", "alice"), ("102", "bob")] {
        assert!(config
            .aors
            .iter()
            .any(|aor| aor.name == name && aor.max_contacts == 1 && aor.contact.is_none()));
        let endpoint = config
            .endpoints
            .iter()
            .find(|endpoint| endpoint.name == number);
        assert!(endpoint.is_some());
        if let Some(endpoint) = endpoint {
            assert_eq!(endpoint.aors, [name]);
            assert_eq!(endpoint.transport, "browser");
            assert!(endpoint.webrtc);
            assert_eq!(endpoint.codecs, [Codec::Pcmu]);
            assert_eq!(endpoint.dtmf, Dtmf::Info);
            assert_eq!(endpoint.context, number);
        }
        assert!(config.auth.iter().any(|auth| auth.username == name));
    }
    assert!(routes.lookup("101", "102").is_some());
    assert!(routes.lookup("102", "101").is_some());
    assert!(routes.lookup("101", "100").is_none());
    assert!(!format!("{config:?}").contains("test-password"));
    Ok(())
}
