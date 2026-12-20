use rusterisk_config::{Config, ConfigError, Destination};

const SETTINGS: &str = r#"
[extensions.101]
password = "sample-a"
[extensions.102]
password = "sample-b"
[extensions.103]
password = "sample-c"
[groups.200]
members = ["101", "102", "103"]
[trunks.gateway]
username = "line"
password = "line-pass"
contact = "sip:line@127.0.0.1:5070"
[[routes]]
from = ["101"]
number = "9"
trunk = "gateway"
send = "0312345678"
"#;

fn destination(config: &Config, dialed: &str) -> Option<Destination> {
    let route = config.phone_routes().lookup("101", dialed)?;
    Some(route.destination)
}

#[test]
fn a_destination_invites_every_phone_that_it_rings() -> Result<(), ConfigError> {
    let config = Config::from_toml(SETTINGS)?;
    for (dialed, invited) in [("102", 1), ("200", 3), ("9", 1)] {
        let invitations = destination(&config, dialed)
            .and_then(|destination| config.phone_routes().invitations(&destination));
        assert_eq!(invitations, Some(invited), "{dialed}");
    }
    let unknown = Destination::Local("104".into());
    assert_eq!(config.phone_routes().invitations(&unknown), None);
    Ok(())
}

#[test]
fn a_destination_reports_the_number_that_the_caller_dialed() -> Result<(), ConfigError> {
    let config = Config::from_toml(SETTINGS)?;
    for dialed in ["102", "200", "9"] {
        let destination = destination(&config, dialed);
        assert_eq!(destination.as_ref().map(Destination::dialed), Some(dialed));
    }
    Ok(())
}
