use rusterisk_config::{Config, ConfigError};

#[test]
fn a_phone_replaces_its_only_contact_while_a_trunk_uses_a_fixed_target() -> Result<(), ConfigError>
{
    let config = Config::from_toml("[extensions.101]\npassword='local'\n[trunks.provider]\nusername='account'\npassword='line'\ncontact='sip:line@127.0.0.1:5070'")?;
    let phone = &config.aors[0];
    assert_eq!(phone.max_contacts, 1);
    assert!(phone.remove_existing);
    assert_eq!(phone.contact, None);
    let trunk = &config.aors[1];
    assert_eq!(trunk.max_contacts, 0);
    assert!(!trunk.remove_existing);
    assert_eq!(trunk.contact.as_deref(), Some("sip:line@127.0.0.1:5070"));
    Ok(())
}
