use rusterisk_config::{Config, ConfigError, Protocol};

fn configuration(protocol: Protocol, contact: &str) -> Result<Config, ConfigError> {
    let mut config = Config::from_toml("[extensions.101]\npassword='sample'")?;
    config.transports[0].protocol = protocol;
    let files = rusterisk_config::TlsFiles {
        certificate: "cert.pem".into(),
        private_key: "key.pem".into(),
    };
    match protocol {
        Protocol::Ws | Protocol::Wss => {
            config.transports[0].bind = config.http.bind;
            config.http.tls = (protocol == Protocol::Wss).then_some(files);
        }
        Protocol::Tls => config.transports[0].tls = Some(files),
        Protocol::Udp | Protocol::Tcp => {}
    }
    config.aors[0].contact = Some(contact.into());
    config.validate_runtime()?;
    Ok(config)
}

fn rejected_at_contact(protocol: Protocol, contact: &str) {
    assert!(
        matches!(configuration(protocol, contact), Err(error) if error.file == "rusterisk.toml" && error.reason.contains("Contact")),
        "{protocol:?}: {contact}"
    );
}

#[test]
fn configured_contacts_preserve_supported_target_octets() -> Result<(), ConfigError> {
    for (protocol, contact) in [
        (
            Protocol::Udp,
            "SIP:%61lice@provider.example:05060;opaque=%2F",
        ),
        (Protocol::Tcp, "sip:phone@[2001:db8::1]:5070;transport=tcp"),
        (Protocol::Tls, "sip:phone@provider.example;transport=tcp"),
        (Protocol::Tls, "sips:phone@provider.example;transport=tcp"),
        (Protocol::Ws, "sip:phone@browser.invalid;transport=ws"),
        (Protocol::Wss, "sips:phone@browser.invalid;transport=ws"),
    ] {
        let config = configuration(protocol, contact)?;
        let Some(aor) = config.aors.first() else {
            return Err(ConfigError {
                file: "rusterisk.toml".into(),
                line: 1,
                reason: "missing address of record".into(),
            });
        };
        assert_eq!(aor.contact.as_deref(), Some(contact));
    }
    Ok(())
}

#[test]
fn deprecated_contact_transports_report_the_contact_option() {
    for contact in [
        "sip:phone@provider.example;transport=tls",
        "sips:phone@provider.example;transport=TLS",
        "sip:phone@provider.example;%74ransport=tls",
    ] {
        rejected_at_contact(Protocol::Tls, contact);
    }
}

#[test]
fn malformed_or_unsupported_contact_components_report_the_contact_option() {
    for contact in [
        "tel:+12025550123",
        "sip:phone:password@provider.example",
        "sip:phone@provider.example?Subject=test",
        "sip:phone@provider.example;method=INVITE",
        "sip:phone@[192.0.2.1]",
        "sip:phone@provider.example;opaque=%gg",
        "sip:phone@provider.example;transport=tcp;TRANSPORT=tcp",
    ] {
        rejected_at_contact(Protocol::Tcp, contact);
    }
}

#[test]
fn contact_roles_are_checked_after_transport_references_are_resolved() {
    for (protocol, contact) in [
        (Protocol::Udp, "sips:phone@provider.example"),
        (Protocol::Tcp, "sips:phone@provider.example;transport=tcp"),
        (Protocol::Ws, "sips:phone@browser.invalid;transport=ws"),
        (Protocol::Udp, "sip:phone@provider.example;transport=tcp"),
        (Protocol::Tls, "sip:phone@provider.example;transport=udp"),
        (Protocol::Wss, "sip:phone@browser.invalid;transport=tcp"),
    ] {
        rejected_at_contact(protocol, contact);
    }
}

#[test]
fn unused_contacts_still_receive_profile_validation() -> Result<(), ConfigError> {
    let mut config = Config::from_toml("[extensions.101]\npassword='sample'")?;
    let mut unused = config.aors[0].clone();
    unused.name = "unused".into();
    unused.contact = Some("sip:phone@provider.example;transport=tls".into());
    config.aors.push(unused);
    let result = config.validate_runtime();
    assert!(
        matches!(result, Err(error) if error.file == "rusterisk.toml" && error.reason.contains("Contact"))
    );
    Ok(())
}

#[test]
fn contact_capacity_is_checked_at_the_original_option() -> Result<(), ConfigError> {
    let mut contact = String::from("sip:phone@provider.example;opaque=");
    contact.push_str(&"a".repeat(2048 - contact.len()));
    let settings = |target: &str| {
        Config::from_toml(&format!("[extensions.101]\npassword='sample'\n[trunks.provider]\nusername='account'\npassword='sample'\ncontact='{target}'"))
    };
    let config = settings(&contact)?;
    assert_eq!(config.aors[1].contact.as_deref(), Some(contact.as_str()));
    contact.push('a');
    let error = settings(&contact);
    assert!(
        matches!(error, Err(ref error) if error.file == "rusterisk.toml" && error.line == 6 && error.reason.contains("2048")),
        "{error:?}"
    );
    Ok(())
}
