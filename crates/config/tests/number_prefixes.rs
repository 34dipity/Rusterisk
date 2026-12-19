use rusterisk_config::{Config, ConfigError, Destination};

const PHONES: &str = r#"
[extensions.101]
password = "sample-a"
[extensions.102]
password = "sample-b"
[trunks.gateway]
username = "line"
password = "line-pass"
contact = "sip:line@127.0.0.1:5070"
[trunks.mobile]
username = "mobile"
password = "mobile-pass"
contact = "sip:mobile@127.0.0.1:5071"
"#;

const OUTSIDE: &str = r#"
[[routes]]
from = ["101"]
prefix = "0"
trunk = "gateway"
"#;

fn settings(routes: &str) -> Result<Config, ConfigError> {
    Config::from_toml(&format!("{PHONES}{routes}"))
}

fn line(config: &Config, from: &str, dialed: &str) -> Option<(String, String)> {
    match config.phone_routes().lookup(from, dialed)?.destination {
        Destination::Trunk {
            dialed: number,
            trunk,
            send,
        } => (number == dialed).then_some((trunk, send)),
        Destination::Local(number) => Some(("local".into(), number)),
    }
}

fn found(trunk: &str, number: &str) -> Option<(String, String)> {
    Some((trunk.into(), number.into()))
}

#[test]
fn a_prefix_sends_the_dialed_number_to_its_trunk() -> Result<(), ConfigError> {
    let config = settings(OUTSIDE)?;
    for dialed in ["0", "0312345678", "01234567890123456789012345678901"] {
        assert_eq!(line(&config, "101", dialed), found("gateway", dialed));
    }
    for dialed in ["", "312345678", "+0312345678", "103"] {
        assert_eq!(line(&config, "101", dialed), None, "{dialed}");
    }
    for from in ["102", "gateway", "unknown"] {
        assert_eq!(line(&config, from, "0312345678"), None, "{from}");
    }
    Ok(())
}

#[test]
fn a_prefix_never_passes_on_text_that_is_not_a_number() -> Result<(), ConfigError> {
    let config = settings(OUTSIDE)?;
    for dialed in [
        "0312345678;phone-context=home",
        "03 12345678",
        "0312345678@other.invalid",
        "03１2",
        "0*31",
        "0+31",
        "012345678901234567890123456789012",
    ] {
        assert_eq!(line(&config, "101", dialed), None, "{dialed}");
    }
    Ok(())
}

#[test]
fn an_international_prefix_keeps_its_plus_sign() -> Result<(), ConfigError> {
    let config = settings(&OUTSIDE.replace("\"0\"", "\"+81\""))?;
    let dialed = "+81312345678";
    assert_eq!(line(&config, "101", dialed), found("gateway", dialed));
    for dialed in ["81312345678", "+82312345678", "+8", "++81"] {
        assert_eq!(line(&config, "101", dialed), None, "{dialed}");
    }
    Ok(())
}

#[test]
fn a_plus_sign_covers_every_international_number() -> Result<(), ConfigError> {
    let config = settings(&OUTSIDE.replace("\"0\"", "\"+\""))?;
    for dialed in ["+81312345678", "+1"] {
        assert_eq!(line(&config, "101", dialed), found("gateway", dialed));
    }
    for dialed in ["+", "++1", "0312345678", "+1a"] {
        assert_eq!(line(&config, "101", dialed), None, "{dialed}");
    }
    Ok(())
}

#[test]
fn the_most_exact_route_decides_a_call() -> Result<(), ConfigError> {
    let exact = r#"
[[routes]]
from = ["101"]
number = "0312345678"
destination = "102"
[[routes]]
from = ["101"]
prefix = "090"
trunk = "mobile"
[[routes]]
from = ["101"]
prefix = "1"
trunk = "gateway"
"#;
    for routes in [format!("{OUTSIDE}{exact}"), format!("{exact}{OUTSIDE}")] {
        let config = settings(&routes)?;
        for (dialed, expected) in [
            ("0312345678", found("local", "102")),
            ("0312345679", found("gateway", "0312345679")),
            ("09012345678", found("mobile", "09012345678")),
            ("09112345678", found("gateway", "09112345678")),
            ("102", found("local", "102")),
            ("110", found("gateway", "110")),
        ] {
            assert_eq!(line(&config, "101", dialed), expected, "{dialed}");
        }
    }
    Ok(())
}

#[test]
fn an_app_can_call_an_outside_number_that_its_caller_can_dial() -> Result<(), ConfigError> {
    let app = r#"
[applications.desk]
password = "desk-pass"
originate_from = ["101"]
destinations = ["0312345678"]
"#;
    assert!(settings(&format!("{OUTSIDE}{app}")).is_ok());
    for (routes, app) in [
        ("", app.to_owned()),
        (OUTSIDE, app.replace("0312345678", "312345678")),
        (OUTSIDE, app.replace("[\"101\"]", "[\"102\"]")),
    ] {
        assert!(settings(&format!("{routes}{app}")).is_err());
    }
    Ok(())
}

#[test]
fn an_invalid_prefix_route_names_its_line() {
    let first = PHONES.lines().count() + 1;
    let added = |text: &str| OUTSIDE.replace("trunk = \"gateway\"", text);
    for (routes, line) in [
        (OUTSIDE.replace("101", "gateway"), first + 2),
        (OUTSIDE.replace("\"0\"", "\"\""), first + 3),
        (OUTSIDE.replace("\"0\"", "\"0*\""), first + 3),
        (OUTSIDE.replace("\"0\"", "\"++\""), first + 3),
        (added("trunk = \"gateway\"\nsend = \"5551200\""), first + 1),
        (added("trunk = \"gateway\"\nnumber = \"0312\""), first + 1),
        (added("destination = \"102\""), first + 1),
        (added("trunk = \"unknown\""), first + 1),
        (OUTSIDE.replace("prefix = \"0\"\n", ""), first + 1),
        (format!("{OUTSIDE}{OUTSIDE}"), first + 8),
    ] {
        let error = settings(&routes).err();
        assert!(
            error
                .as_ref()
                .is_some_and(|error| error.file == "rusterisk.toml" && error.line == line),
            "{routes}\nexpected line {line}, received {error:?}"
        );
    }
}

#[test]
fn prefixes_count_toward_the_route_limit() -> Result<(), ConfigError> {
    let routes = |count: usize| {
        (0..count)
            .map(|index| OUTSIDE.replace("\"0\"", &format!("\"9{index:04}\"")))
            .collect::<String>()
    };
    let config = settings(&routes(4096))?;
    assert_eq!(line(&config, "101", "940951"), found("gateway", "940951"));
    let error = settings(&routes(4097)).err();
    assert!(
        error.is_some_and(|error| error.reason.contains("4096")),
        "accepted one route too many"
    );
    Ok(())
}

#[test]
fn an_explanation_shows_each_prefix_and_its_trunk() -> std::io::Result<()> {
    let mobile = OUTSIDE
        .replace("\"0\"", "\"090\"")
        .replace("gateway", "mobile");
    let config = settings(&format!("{OUTSIDE}{mobile}")).map_err(std::io::Error::other)?;
    let mut output = Vec::new();
    config.phone_routes().explain(&mut output)?;
    let text = String::from_utf8(output).map_err(std::io::Error::other)?;
    for expected in [
        "101 -> 0... -> gateway -> the dialed number\n",
        "101 -> 090... -> mobile -> the dialed number\n",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(!text.contains("102 -> 0"), "{text}");
    Ok(())
}
