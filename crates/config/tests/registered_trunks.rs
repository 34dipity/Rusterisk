use rusterisk_config::{Config, ConfigError};

const OFFICE: &str = r#"
[extensions.101]
password = "sample-a"
aor = "desk"
[trunks.gateway]
username = "line"
password = "line-pass"
"#;

const FIXED: &str = r#"
[trunks.provider]
username = "account"
password = "account-pass"
contact = "sip:line@127.0.0.1:5070"
"#;

#[test]
fn a_trunk_without_a_contact_accepts_one_registration() -> Result<(), ConfigError> {
    let config = Config::from_toml(&format!("{OFFICE}{FIXED}"))?;
    let registered = &config.aors[1];
    assert_eq!(registered.name, "line");
    assert_eq!(registered.contact, None);
    assert_eq!(registered.max_contacts, 1);
    assert!(registered.remove_existing);
    let fixed = &config.aors[2];
    assert_eq!(fixed.name, "trunk.provider");
    assert_eq!(fixed.contact.as_deref(), Some("sip:line@127.0.0.1:5070"));
    assert_eq!(fixed.max_contacts, 0);

    let gateway = &config.endpoints[1];
    assert_eq!(gateway.name, "gateway");
    assert_eq!(gateway.aors, ["line"]);
    assert_eq!(gateway.auth, "inbound.gateway");
    assert_eq!(gateway.outbound_auth, ["gateway"]);
    assert!(!gateway.allow_transfer);
    assert!(config.registrations.is_empty());
    Ok(())
}

#[test]
fn a_registered_trunk_cannot_share_a_registration_address() {
    let trunk_user = OFFICE.lines().count() - 1;
    for (settings, line) in [
        (OFFICE.replace("\"line\"", "\"desk\""), trunk_user),
        (
            format!(
                "{}{FIXED}",
                OFFICE.replace("\"line\"", "\"trunk.provider\"")
            ),
            OFFICE.lines().count() + 3,
        ),
    ] {
        let error = Config::from_toml(&settings).err();
        assert!(
            error.as_ref().is_some_and(|error| error.line == line),
            "{settings}\nexpected line {line}, received {error:?}"
        );
    }
}

#[test]
fn only_a_trunk_with_a_contact_can_register_with_a_provider() {
    let next = OFFICE.lines().count() + 1;
    for (options, line) in [
        (
            "registrar = \"sip:127.0.0.1:5070\"\naddress = \"sip:line@example.org\"",
            next,
        ),
        (
            "contact_user = \"line\"\nregistrar = \"sip:127.0.0.1:5070\"\naddress = \"sip:line@example.org\"",
            next + 1,
        ),
        ("contact_user = \"line\"", next),
        ("address = \"sip:line@example.org\"", next),
    ] {
        let error = Config::from_toml(&format!("{OFFICE}{options}\n")).err();
        assert!(
            error.as_ref().is_some_and(|error| error.line == line),
            "{options}: expected line {line}, received {error:?}"
        );
    }
}
