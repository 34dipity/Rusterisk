use rusterisk_config::{Config, ConfigError, Delegation, Destination};

const OFFICE: &str = r#"
[extensions.101]
password = "sample-a"
[extensions.102]
password = "sample-b"
[trunks.gateway]
username = "line"
password = "line-pass"
contact = "sip:line@127.0.0.1:5070"
[applications.history]
password = "history-pass"
destinations = ["102"]
originate_from = ["101"]
"#;

fn route(options: &str) -> String {
    format!("{OFFICE}[[routes]]\nfrom = [\"101\"]\ntrunk = \"gateway\"\n{options}")
}

#[test]
fn a_call_to_the_line_can_ask_an_app_and_keeps_the_line_as_its_fallback() -> Result<(), ConfigError>
{
    for (options, dialed, send, timeout) in [
        (
            "number = \"901\"\nsend = \"5551200\"\napplication = \"history\"",
            "901",
            "5551200",
            5,
        ),
        (
            "prefix = \"0\"\napplication = \"history\"\ntimeout = 2",
            "0312345678",
            "0312345678",
            2,
        ),
    ] {
        let config = Config::from_toml(&route(options))?;
        let found = config.phone_routes().lookup("101", dialed);
        let expected = Destination::Trunk {
            dialed: dialed.into(),
            trunk: "gateway".into(),
            send: send.into(),
        };
        assert!(
            found.as_ref().is_some_and(|route| {
                route.destination == expected
                    && route.delegation
                        == Some(Delegation {
                            name: "history".into(),
                            timeout,
                        })
            }),
            "{options}: {found:?}"
        );
    }
    Ok(())
}

#[test]
fn a_call_to_the_line_needs_a_known_app_and_a_valid_wait() {
    let line = OFFICE.lines().count() + 1;
    for (options, line) in [
        ("prefix = \"0\"\napplication = \"other\"", line),
        ("prefix = \"0\"\ntimeout = 2", line),
        (
            "prefix = \"0\"\napplication = \"history\"\ntimeout = 0",
            line + 5,
        ),
        (
            "number = \"901\"\nsend = \"5\"\napplication = \"other\"",
            line,
        ),
        ("number = \"901\"\nsend = \"5\"\ntimeout = 2", line),
    ] {
        let error = Config::from_toml(&route(options)).err();
        assert!(
            error.as_ref().is_some_and(|error| error.line == line),
            "{options}: expected line {line}, received {error:?}"
        );
    }
}

#[test]
fn an_app_cannot_place_a_call_that_would_wait_for_an_app() {
    let settings = route("prefix = \"0\"\napplication = \"history\"").replace(
        "destinations = [\"102\"]",
        "destinations = [\"102\", \"0312345678\"]",
    );
    let error = Config::from_toml(&settings).err();
    assert!(error.is_some_and(|error| error.reason == "invalid app destinations"));
}

#[test]
fn an_explanation_names_the_app_of_a_prefix() -> std::io::Result<()> {
    let config = Config::from_toml(&route("prefix = \"0\"\napplication = \"history\""))
        .map_err(std::io::Error::other)?;
    let mut output = Vec::new();
    config.phone_routes().explain(&mut output)?;
    let text = String::from_utf8(output).map_err(std::io::Error::other)?;
    assert!(
        text.contains(
            "101 -> 0... -> app history (fallback if offline or after 5s) -> gateway -> the dialed number\n"
        ),
        "{text}"
    );
    Ok(())
}
