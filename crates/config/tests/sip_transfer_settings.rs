use rusterisk_config::{Config, ConfigError};

#[test]
fn only_local_phones_can_transfer_calls() -> Result<(), ConfigError> {
    let config = Config::from_toml("[extensions.101]\npassword='local'\n[trunks.provider]\nusername='account'\npassword='line'\ncontact='sip:line@127.0.0.1:5070'")?;
    let phone = &config.endpoints[0];
    assert!(phone.allow_transfer && phone.refer_blind_progress);
    assert_eq!(phone.name, "101");
    assert_eq!(phone.aors, ["101"]);
    let trunk = &config.endpoints[1];
    assert_eq!(trunk.name, "provider");
    assert!(!trunk.allow_transfer);
    Ok(())
}
