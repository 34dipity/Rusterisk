use rusterisk_config::{Config, ConfigError, MAX_REGISTRATIONS};

fn registration(index: usize) -> String {
    format!("[trunks.provider{index}]\nusername='account{index}'\npassword='trunk-password'\ncontact='sip:account{index}@127.0.0.1:5070'\nregistrar='sip:provider.example'\naddress='sip:account{index}@provider.example'\n")
}

#[test]
fn trunk_registration_defaults_bound_refresh_and_retry() -> Result<(), ConfigError> {
    let source = format!("[extensions.101]\npassword='sample'\n{}", registration(1));
    let config = Config::from_toml(&source)?;
    let settings = &config.registrations[0];
    assert_eq!(settings.server_uri.as_str(), "sip:provider.example");
    assert_eq!(
        settings.client_uri.as_str(),
        "sip:account1@provider.example"
    );
    assert_eq!(settings.outbound_auth, "provider1");
    assert_eq!(settings.contact_user, "account1");
    assert_eq!(settings.expiration, 3600);
    assert_eq!(settings.retry_interval, 60);
    assert_eq!(settings.forbidden_retry_interval, 0);
    assert_eq!(settings.fatal_retry_interval, 0);
    assert_eq!(settings.max_retries, 10);
    assert!(settings.auth_rejection_permanent);
    Ok(())
}

#[test]
fn the_first_excess_trunk_is_located_in_source_order() -> Result<(), ConfigError> {
    let mut source = String::from("[extensions.101]\npassword='sample'\n");
    for index in (1..=MAX_REGISTRATIONS).rev() {
        source.push_str(&registration(index));
    }
    assert_eq!(
        Config::from_toml(&source)?.registrations.len(),
        MAX_REGISTRATIONS
    );
    let line = source.lines().count() + 1;
    source.push_str(&registration(0));
    let result = Config::from_toml(&source);
    assert!(
        matches!(result, Err(ref error) if error.file=="rusterisk.toml" && error.line==line && error.reason.contains("16")),
        "{result:?}"
    );
    Ok(())
}
