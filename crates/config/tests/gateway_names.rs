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
