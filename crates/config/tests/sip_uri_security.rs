use rusterisk_config::{Config, ConfigError, Protocol, RegistrarUri};

fn registration(server: &str, client: &str) -> Result<Config, ConfigError> {
    let mut config = Config::from_toml("[extensions.101]\npassword='local'\n[trunks.provider]\nusername='account'\npassword='line'\ncontact='sip:line@127.0.0.1:5070'\nregistrar='sip:provider.example'\naddress='sip:account@provider.example'")?;
    config.transports[0].protocol = Protocol::Tls;
    config.transports[0].tls = Some(rusterisk_config::TlsFiles {
        certificate: "certificate.pem".into(),
        private_key: "private.pem".into(),
    });
    let invalid = |error: rusterisk_config::RegistrationUriError| ConfigError {
        file: "rusterisk.toml".into(),
        line: 0,
        reason: error.to_string(),
    };
    config.registrations[0].server_uri =
        RegistrarUri::parse(Protocol::Tls, server).map_err(invalid)?;
    config.registrations[0].client_uri =
        rusterisk_config::RegistrationAddress::parse(client).map_err(invalid)?;
    config.validate_runtime()?;
    Ok(config)
}

#[test]
fn tls_hops_accept_sip_and_sips_roles_without_a_tls_uri_parameter() -> Result<(), ConfigError> {
    for (server, client) in [
        ("sip:provider.example", "sip:account@provider.example"),
        (
            "sip:provider.example;transport=tcp",
            "sip:account@provider.example",
        ),
        ("sips:provider.example", "sips:account@provider.example"),
        (
            "sips:provider.example;transport=tcp",
            "sips:account@provider.example",
        ),
    ] {
        let config = registration(server, client)?;
        let Some(settings) = config.registrations.first() else {
            return Err(ConfigError {
                file: "rusterisk.toml".into(),
                line: 1,
                reason: "missing registration".into(),
            });
        };
        assert_eq!(settings.server_uri.as_str(), server);
        assert_eq!(settings.client_uri.as_str(), client);
        assert_eq!(settings.server_uri.protocol(), Protocol::Tls);
    }
    Ok(())
}

#[test]
fn a_mismatch_between_registrar_and_contact_schemes_is_invalid() {
    for (server, client) in [
        ("sips:provider.example", "sip:account@provider.example"),
        ("sip:provider.example", "sips:account@provider.example"),
    ] {
        assert!(
            matches!(registration(server, client), Err(error) if error.file == "rusterisk.toml" && error.reason.contains("scheme"))
        );
    }
}

#[test]
fn registrars_refuse_deprecated_transport_parameters() {
    for (server, client) in [
        (
            "sip:provider.example;transport=tls",
            "sip:account@provider.example",
        ),
        (
            "sips:provider.example;transport=TLS",
            "sips:account@provider.example",
        ),
        (
            "sip:provider.example;%74ransport=tls",
            "sip:account@provider.example",
        ),
    ] {
        assert!(
            matches!(registration(server, client), Err(error) if error.file == "rusterisk.toml" && error.reason.contains("unsupported"))
        );
        assert!(RegistrarUri::parse(Protocol::Tls, server).is_err());
    }
}
