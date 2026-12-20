use rusterisk_config::{Config, ConfigError, Destination};

const PHONES: &str = r#"
[extensions.101]
password = "sample-a"
[trunks.gateway]
username = "line"
password = "line-pass"
contact = "sip:line@127.0.0.1:5070"
[trunks.mobile]
username = "mobile"
password = "mobile-pass"
contact = "sip:mobile@127.0.0.1:5071"
"#;

fn settings(from: &str, name: &str) -> Result<Config, ConfigError> {
    Config::from_toml(&format!(
        "{PHONES}\n[[routes]]\nfrom = {from}\nnumber = \"{name}\"\ndestination = \"101\"\n"
    ))
}

fn rings(config: &Config, from: &str, name: &str) -> bool {
    config
        .phone_routes()
        .lookup(from, name)
        .is_some_and(|route| route.destination == Destination::Local("101".into()))
}

#[test]
fn a_gateway_calls_the_name_in_its_route() -> Result<(), ConfigError> {
    let longest = "n".repeat(64);
    for name in ["home", "Front.desk_2-a", "s", longest.as_str()] {
        let config = settings(r#"["gateway", "mobile"]"#, name)?;
        assert!(rings(&config, "gateway", name), "{name}");
        assert!(rings(&config, "mobile", name), "{name}");
        assert!(!rings(&config, "101", name), "{name}");
    }
    let config = settings(r#"["gateway"]"#, "home")?;
    for other in ["Home", "home ", "hom", "home2", ""] {
        assert!(!rings(&config, "gateway", other), "{other}");
    }
    assert!(!rings(&config, "mobile", "home"));
    Ok(())
}

#[test]
fn a_phone_still_dials_a_number() {
    for from in [r#"["101"]"#, r#"["gateway", "101"]"#] {
        let refused = settings(from, "home")
            .map(|_| ())
            .map_err(|e| e.to_string());
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.contains("invalid dialed number")),
            "{from}: {refused:?}"
        );
    }
}

#[test]
fn a_name_that_an_address_would_encode_is_refused() {
    let long = "n".repeat(65);
    for name in [
        "",
        " ",
        "home@office",
        "home;user=phone",
        "h%6Fme",
        "家",
        "a b",
        &long,
    ] {
        let refused = settings(r#"["gateway"]"#, name)
            .map(|_| ())
            .map_err(|e| e.to_string());
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.contains("invalid dialed number")),
            "{name}: {refused:?}"
        );
    }
}

#[test]
fn a_trunk_receives_only_numbers() {
    let outside =
        "[[routes]]\nfrom = [\"101\"]\nnumber = \"901\"\ntrunk = \"gateway\"\nsend = \"home\"\n";
    let prefix = "[[routes]]\nfrom = [\"101\"]\nprefix = \"home\"\ntrunk = \"gateway\"\n";
    for route in [outside, prefix] {
        assert!(Config::from_toml(&format!("{PHONES}{route}")).is_err());
    }
}
