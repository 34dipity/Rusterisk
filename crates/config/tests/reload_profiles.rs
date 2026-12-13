use rusterisk_config::{Config, ConfigError, Reload, TlsFiles};

fn configuration() -> Result<Config, ConfigError> {
    let mut config = Config::from_toml(
        r#"
http = "127.0.0.1:8089"
[https]
certificate = "http-certificate.pem"
private_key = "http-key.pem"
[management]
username = "admin"
password = "admin-password"
[extensions.101]
password = "phone-password"
"#,
    )?;
    config.transports.insert(
        0,
        rusterisk_config::Transport {
            name: "secure".into(),
            protocol: rusterisk_config::Protocol::Tls,
            bind: ([127, 0, 0, 1], 5061).into(),
            tls: Some(TlsFiles {
                certificate: "sip-certificate.pem".into(),
                private_key: "sip-key.pem".into(),
            }),
            ca_list_file: Some("roots.pem".into()),
            external_media_address: None,
        },
    );
    config.rtp.end = 10100;
    config.validate_runtime()?;
    Ok(config)
}

#[test]
fn replacement_http_certificates_preserve_the_listener_identity() -> Result<(), ConfigError> {
    let current = configuration()?;
    let mut replacement = current.clone();
    replacement.http.tls = Some(TlsFiles {
        certificate: "replacement-certificate.pem".into(),
        private_key: "replacement-key.pem".into(),
    });
    assert_eq!(current.reload(&replacement), Reload::Apply);
    assert_eq!(replacement.http.bind, current.http.bind);
    assert_ne!(replacement.http.tls, current.http.tls);
    Ok(())
}

#[test]
fn sip_certificates_and_trust_roots_are_starting_profiles() -> Result<(), ConfigError> {
    let current = configuration()?;
    let mut replacement = current.clone();
    replacement.transports[0].tls = Some(TlsFiles {
        certificate: "replacement-sip-certificate.pem".into(),
        private_key: "replacement-sip-key.pem".into(),
    });
    replacement.transports[0].ca_list_file = Some("replacement-roots.pem".into());
    assert_eq!(current.reload(&replacement), Reload::Apply);
    assert_eq!(replacement.transports[0].bind, current.transports[0].bind);
    Ok(())
}

#[test]
fn advertised_media_addresses_apply_to_new_calls_without_rebinding() -> Result<(), ConfigError> {
    let current = configuration()?;
    let mut replacement = current.clone();
    replacement.transports[1].external_media_address = Some([192, 0, 2, 10].into());
    assert_eq!(current.reload(&replacement), Reload::Apply);
    assert_eq!(replacement.transports[1].bind, current.transports[1].bind);
    Ok(())
}

#[test]
fn ice_profile_replacement_preserves_the_rtp_socket_range() -> Result<(), ConfigError> {
    let current = configuration()?;
    let mut replacement = current.clone();
    replacement.rtp.stun = Some("stun.example:3478".into());
    replacement.rtp.turn = Some("turn.example:3478".into());
    replacement.rtp.turn_username = Some("replacement-user".into());
    replacement.rtp.turn_password = Some(replacement.auth[0].password.clone());
    replacement.validate_runtime()?;
    assert_eq!(current.reload(&replacement), Reload::Apply);
    assert_eq!(replacement.rtp.start, current.rtp.start);
    assert_eq!(replacement.rtp.end, current.rtp.end);
    Ok(())
}

#[test]
fn listener_addresses_encryption_modes_and_transport_identity_require_restart(
) -> Result<(), ConfigError> {
    let current = configuration()?;
    let mut moved_http = current.clone();
    moved_http.http.bind.set_port(8090);
    let mut plaintext_http = current.clone();
    plaintext_http.http.tls = None;
    let mut moved_sip = current.clone();
    moved_sip.transports[1].bind.set_port(5070);
    let mut renamed_sip = current.clone();
    renamed_sip.transports[1].name = "replacement-listener".into();
    let mut changed_protocol = current.clone();
    changed_protocol.transports[1].protocol = rusterisk_config::Protocol::Tcp;
    let mut reordered = current.clone();
    reordered.transports.swap(0, 1);
    let mut removed = current.clone();
    assert!(removed.transports.pop().is_some());
    for replacement in [
        moved_http,
        plaintext_http,
        moved_sip,
        renamed_sip,
        changed_protocol,
        reordered,
        removed,
    ] {
        assert_eq!(current.reload(&replacement), Reload::RestartRequired);
    }
    Ok(())
}

#[test]
fn rtp_socket_range_changes_require_restart() -> Result<(), ConfigError> {
    let current = configuration()?;
    for (start, end) in [(10002, 10100), (10000, 10102)] {
        let mut replacement = current.clone();
        replacement.rtp.start = start;
        replacement.rtp.end = end;
        assert_eq!(current.reload(&replacement), Reload::RestartRequired);
    }
    Ok(())
}
