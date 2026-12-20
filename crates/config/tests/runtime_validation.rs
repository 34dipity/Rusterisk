use rusterisk_config::{
    Config, ConfigError, Identify, Protocol, TlsFiles, MAX_REGISTRATIONS, MAX_TRANSPORTS,
};

fn configuration() -> Result<Config, ConfigError> {
    Config::from_toml(
        r#"
[management]
username = "admin"
password = "test-password"
[extensions.101]
password = "phone-password"
[extensions.102]
password = "browser-password"
webrtc = true
[trunks.provider]
username = "account"
password = "trunk-password"
contact = "sip:account@provider.example"
registrar = "sip:provider.example;transport=udp"
address = "sip:account@provider.example"
"#,
    )
}

fn missing(reason: impl Into<String>) -> ConfigError {
    ConfigError {
        file: "runtime_validation.rs".into(),
        line: 0,
        reason: reason.into(),
    }
}

fn first<T>(values: &mut [T]) -> Result<&mut T, ConfigError> {
    values
        .first_mut()
        .ok_or_else(|| missing("fixture object is missing"))
}

#[derive(Clone, Copy, Debug)]
enum Mutation {
    WildcardOrigin,
    EmptyCodecs,
    InvertedAorExpiry,
    UnsupportedContact,
    TransportCapacity,
    ObjectNameCapacity,
    MissingReference,
}

impl Mutation {
    const ALL: [Self; 7] = [
        Self::WildcardOrigin,
        Self::EmptyCodecs,
        Self::InvertedAorExpiry,
        Self::UnsupportedContact,
        Self::TransportCapacity,
        Self::ObjectNameCapacity,
        Self::MissingReference,
    ];

    fn apply(self, config: &mut Config) -> Result<(), ConfigError> {
        match self {
            Self::WildcardOrigin => config.origins.push("*".into()),
            Self::EmptyCodecs => first(&mut config.endpoints)?.codecs.clear(),
            Self::InvertedAorExpiry => {
                let aor = first(&mut config.aors)?;
                aor.minimum_expiration = 61;
                aor.maximum_expiration = 60;
            }
            Self::UnsupportedContact => {
                first(&mut config.aors)?.contact = Some("sip:127.0.0.1;transport=tls".into());
            }
            Self::TransportCapacity => {
                let prototype = first(&mut config.transports)?.clone();
                for index in config.transports.len()..=MAX_TRANSPORTS {
                    let mut transport = prototype.clone();
                    transport.name = format!("extra-{index}");
                    let port =
                        u16::try_from(10000 + index).map_err(|error| missing(error.to_string()))?;
                    transport.bind.set_port(port);
                    config.transports.push(transport);
                }
            }
            Self::ObjectNameCapacity => first(&mut config.endpoints)?.name = "x".repeat(129),
            Self::MissingReference => first(&mut config.endpoints)?.transport = "absent".into(),
        }
        Ok(())
    }
}

fn refused(config: &Config) -> Result<ConfigError, ConfigError> {
    let result: Result<(), ConfigError> = config.validate_runtime();
    let error = result
        .err()
        .ok_or_else(|| missing("invalid runtime settings were accepted"))?;
    assert_eq!(error.file, "rusterisk.toml");
    assert!(!error.reason.is_empty());
    Ok(error)
}

#[test]
fn runtime_validation_rejects_mutated_public_values_capacity_and_references(
) -> Result<(), ConfigError> {
    configuration()?.validate_runtime()?;
    for mutation in Mutation::ALL {
        let mut candidate = configuration()?;
        mutation.apply(&mut candidate)?;
        refused(&candidate).map_err(|error| missing(format!("{mutation:?}: {error}")))?;
    }
    Ok(())
}

#[test]
fn runtime_validation_preserves_existing_unsigned_and_optional_setting_contracts(
) -> Result<(), ConfigError> {
    for (seconds, context) in [(0, ""), (u32::MAX, "unlisted context : literal")] {
        let mut candidate = configuration()?;
        first(&mut candidate.aors)?.default_expiration = seconds;
        first(&mut candidate.endpoints)?.context = context.into();
        let registration = first(&mut candidate.registrations)?;
        registration.expiration = seconds;
        registration.retry_interval = seconds;
        registration.forbidden_retry_interval = seconds;
        registration.fatal_retry_interval = seconds;
        registration.max_retries = seconds;
        registration.max_random_initial_delay = seconds;
        candidate.validate_runtime()?;
    }
    let mut phones = configuration()?;
    phones.users.clear();
    phones.validate_runtime()
}

#[test]
fn runtime_validation_preserves_requested_ephemeral_listeners_and_media_ports(
) -> Result<(), ConfigError> {
    for media in [(10000, 20000), (0, 0)] {
        let mut candidate = configuration()?;
        candidate.http.bind.set_port(0);
        let websocket = candidate
            .transports
            .iter()
            .find(|transport| transport.protocol == Protocol::Ws)
            .ok_or_else(|| missing("fixture WebSocket transport is missing"))?;
        assert_eq!(websocket.bind.port(), 8088);
        first(&mut candidate.transports)?.bind.set_port(0);
        candidate.rtp.start = media.0;
        candidate.rtp.end = media.1;
        candidate.validate_runtime()?;
    }
    Ok(())
}

#[test]
fn runtime_ephemeral_media_requires_both_zeros() -> Result<(), ConfigError> {
    for (start, end) in [(0, 10001), (10000, 0), (10001, 10002), (10000, 10000)] {
        let mut candidate = configuration()?;
        candidate.rtp.start = start;
        candidate.rtp.end = end;
        refused(&candidate)?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum AccessMutation {
    PublicPlaintext,
    UnencryptedTlsMaterial,
    MissingTlsMaterial,
    DuplicateUser,
    DuplicateEndpoint,
    AorContactCapacity,
    EmptyAorReferences,
    OutboundAuthCapacity,
}

impl AccessMutation {
    const ALL: [Self; 8] = [
        Self::PublicPlaintext,
        Self::UnencryptedTlsMaterial,
        Self::MissingTlsMaterial,
        Self::DuplicateUser,
        Self::DuplicateEndpoint,
        Self::AorContactCapacity,
        Self::EmptyAorReferences,
        Self::OutboundAuthCapacity,
    ];

    fn apply(self, config: &mut Config) -> Result<(), ConfigError> {
        match self {
            Self::PublicPlaintext => config.http.bind.set_ip([0, 0, 0, 0].into()),
            Self::UnencryptedTlsMaterial => {
                first(&mut config.transports)?.tls = Some(TlsFiles {
                    certificate: "certificate.pem".into(),
                    private_key: "key.pem".into(),
                });
            }
            Self::MissingTlsMaterial => {
                let mut transport = secure_transport();
                transport.tls = None;
                config.transports.push(transport);
            }
            Self::DuplicateUser => {
                let user = first(&mut config.users)?.clone();
                config.users.push(user);
            }
            Self::DuplicateEndpoint => {
                let endpoint = first(&mut config.endpoints)?.clone();
                config.endpoints.push(endpoint);
            }
            Self::AorContactCapacity => first(&mut config.aors)?.max_contacts = 17,
            Self::EmptyAorReferences => first(&mut config.endpoints)?.aors.clear(),
            Self::OutboundAuthCapacity => {
                first(&mut config.endpoints)?.outbound_auth =
                    std::iter::repeat_n("credential".into(), 9).collect();
            }
        }
        Ok(())
    }
}

fn secure_transport() -> rusterisk_config::Transport {
    rusterisk_config::Transport {
        name: "secure".into(),
        protocol: Protocol::Tls,
        bind: ([127, 0, 0, 1], 5061).into(),
        tls: Some(TlsFiles {
            certificate: "certificate.pem".into(),
            private_key: "key.pem".into(),
        }),
        ca_list_file: Some("trust.pem".into()),
        external_media_address: None,
    }
}

#[test]
fn runtime_validation_checks_access_tls_and_object_shapes_before_io() -> Result<(), ConfigError> {
    for mutation in AccessMutation::ALL {
        let mut candidate = configuration()?;
        mutation.apply(&mut candidate)?;
        refused(&candidate).map_err(|error| missing(format!("{mutation:?}: {error}")))?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum RegistrationMutation {
    Capacity,
    Protocol,
    ContactUser,
}

impl RegistrationMutation {
    const ALL: [Self; 3] = [Self::Capacity, Self::Protocol, Self::ContactUser];

    fn apply(self, config: &mut Config) -> Result<(), ConfigError> {
        match self {
            Self::Capacity => {
                let prototype = first(&mut config.registrations)?.clone();
                for index in config.registrations.len()..=MAX_REGISTRATIONS {
                    let mut registration = prototype.clone();
                    registration.name = format!("extra-{index}");
                    config.registrations.push(registration);
                }
            }
            Self::Protocol => {
                config.transports.push(secure_transport());
                first(&mut config.registrations)?.transport = "secure".into();
            }
            Self::ContactUser => {
                first(&mut config.registrations)?.contact_user = "unsafe@host".into();
            }
        }
        Ok(())
    }
}

#[test]
fn runtime_validation_checks_registration_profiles_before_io() -> Result<(), ConfigError> {
    for mutation in RegistrationMutation::ALL {
        let mut candidate = configuration()?;
        mutation.apply(&mut candidate)?;
        refused(&candidate).map_err(|error| missing(format!("{mutation:?}: {error}")))?;
    }
    Ok(())
}

#[test]
fn runtime_validation_keeps_tls_file_io_outside_the_pure_value_check() -> Result<(), ConfigError> {
    let mut config = Config::from_toml(
        r#"
[https]
certificate="runtime-validation-missing/http.pem"
private_key="runtime-validation-missing/http-key.pem"
[extensions.101]
webrtc=true
password="sample"
"#,
    )?;
    config.transports.push(secure_transport());
    config.validate_runtime()
}

#[test]
fn runtime_validation_checks_every_password_entry() -> Result<(), ConfigError> {
    let mut candidate = configuration()?;
    first(&mut candidate.auth)?.username.clear();
    assert_eq!(refused(&candidate)?.reason, "missing username");
    let mut candidate = configuration()?;
    first(&mut candidate.auth)?.realm = "x".repeat(4097);
    assert_eq!(
        refused(&candidate)?.reason,
        "realm exceeds its byte capacity"
    );
    first(&mut candidate.auth)?.realm = "x".repeat(4096);
    candidate.validate_runtime()
}

#[test]
fn runtime_validation_accepts_each_limit_and_refuses_the_next_value() -> Result<(), ConfigError> {
    let mut candidate = configuration()?;
    let aor = first(&mut candidate.aors)?;
    aor.max_contacts = 16;
    aor.minimum_expiration = 60;
    aor.maximum_expiration = 60;
    let endpoint = first(&mut candidate.endpoints)?;
    let codec = endpoint.codecs[0];
    endpoint.codecs.resize(4096, codec);
    candidate.validate_runtime()?;
    first(&mut candidate.endpoints)?.codecs.push(codec);
    assert_eq!(
        refused(&candidate)?.reason,
        "endpoint requires a bounded nonempty codec list"
    );
    Ok(())
}

#[test]
fn runtime_validation_accepts_256_signaling_objects() -> Result<(), ConfigError> {
    let mut candidate = configuration()?;
    let objects = candidate.transports.len()
        + candidate.auth.len()
        + candidate.aors.len()
        + candidate.endpoints.len()
        + candidate.registrations.len();
    let address = Identify {
        endpoint: "101".into(),
        address: [127, 0, 0, 1].into(),
    };
    candidate.identify.resize(256 - objects, address.clone());
    candidate.validate_runtime()?;
    candidate.identify.push(address);
    assert_eq!(
        refused(&candidate)?.reason,
        "signaling object capacity exceeded"
    );
    Ok(())
}
