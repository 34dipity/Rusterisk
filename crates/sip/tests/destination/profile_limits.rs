use crate::profiles;
use rusterisk_config::{Codec, Config, Protocol};
use rusterisk_sip::{DialResource, OutboundProfile, SipError};

const LONGEST: usize = 4096;

fn config() -> Result<Config, SipError> {
    let mut config = profiles::phone("phone", "auth", "static", "phone", "password")?;
    profiles::transport(&mut config, "stream", Protocol::Tls);
    profiles::outbound(&mut config, "user", "password", "realm")?;
    config.aors[0].contact = Some("sip:phone@example.test".into());
    Ok(config)
}

#[test]
fn a_dialed_resource_names_one_endpoint_and_an_optional_user() {
    let longest = "x".repeat(128);
    for (user, endpoint) in [("+*-#._aZ9", "phone"), (longest.as_str(), longest.as_str())] {
        let resource = format!("{user}@{endpoint}");
        for source in [endpoint, resource.as_str()] {
            let parsed = DialResource::parse(source).map(DialResource::endpoint);
            assert_eq!(parsed.ok(), Some(endpoint));
        }
    }
    for refused in [
        "",
        "@phone",
        "user@",
        "a b@phone",
        "a@b@c",
        &format!("{longest}x"),
        &format!("user@{longest}x"),
        &format!("{longest}x@phone"),
    ] {
        assert!(DialResource::parse(refused).is_err(), "{refused}");
    }
}

#[test]
fn a_captured_profile_limits_each_setting_to_4096_octets() -> Result<(), SipError> {
    type Setting = fn(&mut Config, String);
    let settings: [(&str, Setting); 10] = [
        ("transport", |config, value| {
            config.transports[0].name.clone_from(&value);
            config.endpoints[0].transport = value;
        }),
        ("auth", |config, value| config.endpoints[0].auth = value),
        ("context", |config, value| {
            config.endpoints[0].context = value;
        }),
        ("aor", |config, value| {
            config.endpoints[0].aors = Vec::from([value]);
        }),
        ("outbound_auth", |config, value| {
            config.auth[1].name.clone_from(&value);
            config.endpoints[0].outbound_auth = Vec::from([value]);
        }),
        ("username", |config, value| config.auth[1].username = value),
        ("realm", |config, value| config.auth[1].realm = value),
        ("ca_list_file", |config, value| {
            config.transports[0].ca_list_file = Some(value);
        }),
        ("certificate", |config, value| {
            if let Some(files) = &mut config.transports[0].tls {
                files.certificate = value;
            }
        }),
        ("private_key", |config, value| {
            if let Some(files) = &mut config.transports[0].tls {
                files.private_key = value;
            }
        }),
    ];
    for (name, set) in settings {
        for (length, accepted) in [(LONGEST, true), (LONGEST + 1, false)] {
            let mut config = config()?;
            set(&mut config, "x".repeat(length));
            let captured = OutboundProfile::capture(&config, "phone");
            assert_eq!(captured.is_ok(), accepted, "{name} {length}");
        }
    }
    Ok(())
}

#[test]
fn a_profile_accepts_the_address_that_its_listener_received() -> Result<(), SipError> {
    for (requested, bound, accepted) in [
        ("0.0.0.0:0", "192.0.2.1:5060", true),
        ("0.0.0.0:5060", "192.0.2.1:5060", true),
        ("192.0.2.1:0", "192.0.2.1:5060", true),
        ("192.0.2.1:5060", "192.0.2.1:5060", true),
        ("0.0.0.0:0", "192.0.2.1:0", false),
        ("0.0.0.0:0", "233.252.0.1:5060", false),
        ("0.0.0.0:0", "[2001:db8::1]:5060", false),
        ("192.0.2.1:0", "192.0.2.2:5060", false),
        ("0.0.0.0:5060", "192.0.2.1:5061", false),
    ] {
        let mut config = config()?;
        config.transports[0].bind = requested.parse()?;
        let profile = OutboundProfile::capture(&config, "phone")?;
        let other = profile
            .clone()
            .bind_address("192.0.2.9:9".parse()?, bound.parse()?);
        assert!(other.is_err());
        let result = profile.bind_address(requested.parse()?, bound.parse()?);
        assert_eq!(result.is_ok(), accepted, "{requested} {bound}");
    }
    Ok(())
}

#[test]
fn debug_output_names_the_profile_without_its_credentials() -> Result<(), SipError> {
    let profile = OutboundProfile::capture(&config()?, "phone")?;
    assert_eq!(
        format!("{profile:?}"),
        r#"OutboundProfile { endpoint: "phone", transport: "stream", .. }"#
    );
    Ok(())
}

#[test]
fn a_captured_profile_limits_the_number_of_references() -> Result<(), SipError> {
    for (count, accepted) in [(LONGEST, true), (LONGEST + 1, false)] {
        let mut codecs = config()?;
        codecs.endpoints[0].codecs = vec![Codec::Pcmu; count];
        let mut addresses = config()?;
        addresses.endpoints[0].aors = vec![String::new(); count];
        for config in [codecs, addresses] {
            let captured = OutboundProfile::capture(&config, "phone");
            assert_eq!(captured.is_ok(), accepted, "{count}");
        }
    }
    for (count, accepted) in [(8, true), (9, false)] {
        let mut config = config()?;
        config.endpoints[0].outbound_auth = vec!["remote".into(); count];
        let captured = OutboundProfile::capture(&config, "phone");
        assert_eq!(captured.is_ok(), accepted, "{count}");
    }
    for (length, accepted) in [(2048, true), (2049, false)] {
        let mut config = config()?;
        config.aors[0].contact = Some(format!("{:x<length$}", "sip:phone@example.test;extension="));
        let captured = OutboundProfile::capture(&config, "phone");
        assert_eq!(captured.is_ok(), accepted, "{length}");
    }
    Ok(())
}
