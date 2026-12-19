use rusterisk_config::{Config, ConfigError, Identify};

const PHONE: &str = "[extensions.101]\npassword='sample'\n";

fn refused(text: &str) -> Option<(usize, String)> {
    Config::from_toml(text)
        .err()
        .map(|error| (error.line, error.reason))
}

#[test]
fn a_refused_name_points_to_its_setting() {
    let line = "username='account'\npassword='sample'\ncontact='sip:line@127.0.0.1:5070'\n";
    let registered = "registrar='sip:127.0.0.1:5070'\naddress='sip:line@provider.example'\n";
    for (settings, line, reason) in [
        (
            "username='two words'\n".to_owned(),
            3,
            "invalid or duplicate authentication name",
        ),
        (
            "[extensions.102]\nusername='101'\npassword='sample'\n".to_owned(),
            4,
            "invalid or duplicate authentication name",
        ),
        (
            "[groups.desk]\nmembers=['101']\n".to_owned(),
            3,
            "expected a distinct group number",
        ),
        (
            "[groups.101]\nmembers=['101']\n".to_owned(),
            3,
            "expected a distinct group number",
        ),
        (
            format!("[trunks.'two words']\n{line}"),
            3,
            "expected a named trunk",
        ),
        (format!("[trunks.102]\n{line}"), 3, "expected a named trunk"),
        (
            format!("[trunks.line]\n{line}contact_user='line'\n"),
            7,
            "invalid registration contact user",
        ),
        (
            format!("[trunks.line]\n{line}{registered}contact_user='two words'\n"),
            9,
            "invalid registration contact user",
        ),
    ] {
        let text = format!("{PHONE}{settings}");
        assert_eq!(refused(&text), Some((line, reason.to_owned())), "{text}");
    }
}

#[test]
fn a_management_password_has_1_to_256_printable_characters() {
    let management = |password: &str| {
        format!("{PHONE}[management]\nusername='operator'\npassword=\"{password}\"\n")
    };
    assert_eq!(refused(&management(&"x".repeat(256))), None);
    for password in [String::new(), "x".repeat(257), "line\\nbreak".to_owned()] {
        assert_eq!(
            refused(&management(&password)),
            Some((5, "invalid management password".to_owned())),
            "{password}"
        );
    }
}

#[derive(Clone, Copy, Debug)]
enum Missing {
    EndpointTransport,
    EndpointPassword,
    OutboundPassword,
    Address,
    RegistrationPassword,
    IdentifiedEndpoint,
}

impl Missing {
    const ALL: [Self; 6] = [
        Self::EndpointTransport,
        Self::EndpointPassword,
        Self::OutboundPassword,
        Self::Address,
        Self::RegistrationPassword,
        Self::IdentifiedEndpoint,
    ];

    fn apply(self, config: &mut Config) {
        let absent = || "absent".to_owned();
        match self {
            Self::EndpointTransport => config.endpoints[0].transport = absent(),
            Self::EndpointPassword => config.endpoints[0].auth = absent(),
            Self::OutboundPassword => config.endpoints[0].outbound_auth.push(absent()),
            Self::Address => config.endpoints[0].aors.push(absent()),
            Self::RegistrationPassword => config.registrations[0].outbound_auth = absent(),
            Self::IdentifiedEndpoint => config.identify.push(Identify {
                endpoint: absent(),
                address: [127, 0, 0, 1].into(),
            }),
        }
    }

    const fn reason(self) -> &'static str {
        match self {
            Self::EndpointTransport
            | Self::EndpointPassword
            | Self::OutboundPassword
            | Self::Address => "unresolved reference in endpoint 101",
            Self::RegistrationPassword => "unresolved registration reference",
            Self::IdentifiedEndpoint => "unresolved identify endpoint",
        }
    }
}

fn registered_line() -> Result<Config, ConfigError> {
    Config::from_toml(&format!(
        "{PHONE}[trunks.line]\nusername='account'\npassword='sample'\ncontact='sip:line@127.0.0.1:5070'\nregistrar='sip:127.0.0.1:5070'\naddress='sip:line@provider.example'\n"
    ))
}

#[test]
fn a_missing_object_names_the_setting_that_refers_to_it() -> Result<(), ConfigError> {
    for missing in Missing::ALL {
        let mut config = registered_line()?;
        missing.apply(&mut config);
        let error = config.validate_runtime().err().map(|error| error.reason);
        assert_eq!(error.as_deref(), Some(missing.reason()), "{missing:?}");
    }
    Ok(())
}

#[test]
fn an_endpoint_can_use_eight_outbound_passwords_and_an_identified_address(
) -> Result<(), ConfigError> {
    let mut config = registered_line()?;
    let known = config.auth[0].name.clone();
    config.endpoints[0].outbound_auth = std::iter::repeat_n(known, 8).collect();
    config.identify.push(Identify {
        endpoint: "101".into(),
        address: [127, 0, 0, 1].into(),
    });
    config.validate_runtime()
}

#[test]
fn an_error_shows_its_place_and_hides_passwords() -> Result<(), ConfigError> {
    let error = ConfigError {
        file: "rusterisk.toml".into(),
        line: 7,
        reason: "invalid password".into(),
    };
    assert_eq!(error.to_string(), "rusterisk.toml:7: invalid password");
    let password = &Config::from_toml(PHONE)?.auth[0].password;
    assert_eq!(format!("{password:?}"), "[redacted]");
    Ok(())
}

#[test]
fn an_app_needs_a_plain_name_a_bounded_password_and_at_most_64_callers() {
    let app = |name: &str, password: &str, callers: usize| {
        let callers = ["'101'"].repeat(callers).join(",");
        format!("{PHONE}[applications.{name}]\npassword=\"{password}\"\ndestinations=['101']\noriginate_from=[{callers}]\n")
    };
    let longest = "x".repeat(256);
    assert_eq!(refused(&app("desk", &longest, 64)), None);
    let credentials = Some((4, "invalid app name or password".to_owned()));
    assert_eq!(refused(&app("'two words'", "sample", 1)), credentials);
    for password in ["", "line\\nbreak", &format!("{longest}x")] {
        assert_eq!(
            refused(&app("desk", password, 1)),
            credentials,
            "{password}"
        );
    }
    assert_eq!(
        refused(&app("desk", "sample", 65)),
        Some((
            3,
            "apps can only originate from local extensions".to_owned()
        ))
    );
}
