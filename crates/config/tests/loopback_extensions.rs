use rusterisk_config::{Config, ConfigError, Destination};
use std::path::Path;

#[test]
fn loopback_extensions_route_to_registered_phones_without_an_app() -> Result<(), ConfigError> {
    let config = Config::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config"))?;
    assert!(!config.http_enabled());
    for (source, number) in [("101", "102"), ("102", "101")] {
        let route = config.phone_routes().lookup(source, number);
        assert!(
            matches!(route, Some(rusterisk_config::CallRoute { destination: rusterisk_config::Destination::Local(target), delegation: None }) if target == number)
        );
    }
    Ok(())
}

#[test]
fn each_phone_example_has_one_configuration_file() -> std::io::Result<()> {
    for directory in ["config", "examples/office"] {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(directory);
        let names = std::fs::read_dir(base)?
            .map(|entry| entry.map(|file| file.file_name()))
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(names, ["rusterisk.toml"], "{directory}");
    }
    Ok(())
}

#[test]
fn test_line_rings_two_desks_and_offers_a_third_phone_and_an_outbound_number() -> std::io::Result<()>
{
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/office");
    let config = Config::load(&base).map_err(std::io::Error::other)?;
    assert!(!config.http_enabled());
    let routes = config.phone_routes();
    for number in ["5550100", "5550101"] {
        let route = routes
            .lookup("gateway", number)
            .ok_or_else(|| std::io::Error::other("Missing incoming line"))?;
        assert_eq!(route.destination, Destination::Local("600".into()));
        assert!(route.delegation.is_none());
    }
    let group = routes
        .ring("600")
        .ok_or_else(|| std::io::Error::other("Missing desks"))?;
    assert_eq!(group.members, ["101", "102"]);
    assert_eq!(group.timeout, 15);
    assert_eq!(group.busy.as_deref(), Some("103"));
    assert_eq!(group.no_answer.as_deref(), Some("103"));
    assert!(matches!(
        routes.lookup("101","901").map(|route|route.destination),
        Some(Destination::Trunk {dialed, trunk, send}) if dialed == "901" && trunk == "gateway" && send == "5551200"
    ));
    assert!(routes.lookup("102", "901").is_none());
    for account in ["alice", "bob", "charlie", "gateway"] {
        assert!(config.auth.iter().any(|auth| auth.username == account));
    }
    Ok(())
}
