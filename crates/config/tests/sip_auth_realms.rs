use rusterisk_config::{Config, ConfigError};

fn config(realm: Option<&str>) -> Result<Config, ConfigError> {
    let mut config = Config::from_toml("[extensions.101]\npassword='local'\n[trunks.provider]\nusername='account'\npassword='line'\ncontact='sip:line@127.0.0.1:5070'")?;
    if let Some(realm) = realm {
        config.auth[0].realm = realm.into();
    }
    Ok(config)
}

#[test]
fn outbound_trunk_authentication_accepts_the_providers_realm() -> Result<(), ConfigError> {
    let config = config(None)?;
    assert_eq!(config.auth[0].inbound_realm(), "rusterisk");
    let endpoint = &config.endpoints[1];
    let outbound = &config.auth[1];
    assert_eq!(endpoint.outbound_auth, [outbound.name.as_str()]);
    assert_ne!(endpoint.auth, outbound.name);
    assert!(outbound.realm.is_empty());
    assert!(outbound.matches_outbound_realm("provider.example"));
    assert!(outbound.matches_outbound_realm("another-provider"));
    Ok(())
}

#[test]
fn named_realms_match_exactly_and_an_outbound_wildcard_remains_explicit() -> Result<(), ConfigError>
{
    let named = config(Some("provider.example"))?;
    let named = &named.auth[0];
    assert_eq!(named.inbound_realm(), "provider.example");
    assert!(named.matches_outbound_realm("provider.example"));
    assert!(!named.matches_outbound_realm("PROVIDER.example"));
    assert!(!named.matches_outbound_realm("another-provider"));
    let wildcard = config(Some("*"))?;
    let wildcard = &wildcard.auth[0];
    assert_eq!(wildcard.inbound_realm(), "*");
    assert!(wildcard.matches_outbound_realm("provider.example"));
    Ok(())
}

#[test]
fn the_server_realm_applies_to_inbound_phone_and_trunk_challenges_only() -> Result<(), ConfigError>
{
    let mut config = config(None)?;
    config.bind_phone_realm(0x0011_2233_4455_6677_8899_aabb_ccdd_eeff_u128.to_be_bytes());
    for index in [0, 2] {
        assert_eq!(
            config.auth[index].inbound_realm(),
            "rusterisk.00112233445566778899aabbccddeeff.invalid"
        );
    }
    assert!(config.auth[1].realm.is_empty());
    assert!(config.auth[1].matches_outbound_realm("provider.example"));
    Ok(())
}

#[test]
fn binding_the_database_preserves_explicit_inbound_realms() -> Result<(), ConfigError> {
    let mut config = config(Some("desk.example"))?;
    config.bind_phone_realm([7; 16]);
    assert_eq!(config.auth[0].inbound_realm(), "desk.example");
    Ok(())
}
