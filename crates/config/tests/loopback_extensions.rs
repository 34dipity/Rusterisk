use rusterisk_config::{Application, Config, ConfigError};
use std::path::Path;

#[test]
fn loopback_extensions_route_to_registered_phones_without_an_app() -> Result<(), ConfigError> {
    let config = Config::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config"))?;
    assert!(!config.http_enabled());
    for (source, number) in [("101", "102"), ("102", "101")] {
        let route = config
            .phone_routes()
            .and_then(|routes| routes.lookup(source, number));
        assert!(
            matches!(route, Some(rusterisk_config::CallRoute { destination: rusterisk_config::Destination::Local(target), delegation: None }) if target == number)
        );
    }
    Ok(())
}

#[test]
fn test_line_rings_two_desks_and_offers_a_third_phone_and_an_outbound_number() -> std::io::Result<()>
{
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
    let directory = tempfile::tempdir()?;
    for name in ["http.conf", "ari.conf", "rtp.conf"] {
        std::fs::copy(base.join(name), directory.path().join(name))?;
    }
    for name in ["pjsip.conf", "extensions.conf"] {
        let mut text = std::fs::read_to_string(base.join(name))?;
        text.push_str(&std::fs::read_to_string(
            base.join(format!("test-line-{name}")),
        )?);
        std::fs::write(directory.path().join(name), text)?;
    }
    let config = Config::load(directory.path()).map_err(std::io::Error::other)?;
    for (context, number, priority, targets) in [
        ("from-line", "5550101", 1, &["PJSIP/alice", "PJSIP/bob"][..]),
        ("from-line", "5550101", 2, &["PJSIP/charlie"]),
        ("internal", "103", 1, &["PJSIP/charlie"]),
        ("internal", "901", 1, &["PJSIP/5551200@gateway"]),
    ] {
        let index = config
            .dialplan
            .position(context, number, priority)
            .ok_or_else(|| std::io::Error::other("Missing test line route"))?;
        assert!(
            matches!(&config.dialplan.steps[usize::from(index)].application, Application::Dial { destinations, .. } if destinations == targets)
        );
    }
    for account in ["alice", "bob", "charlie", "gateway"] {
        assert!(config.auth.iter().any(|auth| auth.username == account));
    }
    Ok(())
}
