use std::{io, net::SocketAddr};
use xtask::server_distribution::ServerRuntimeConfig;

fn sample(path: &str) -> io::Result<Vec<u8>> {
    Ok(match path {
        "config/rusterisk.toml" => include_bytes!("../../config/rusterisk.toml").to_vec(),
        _ => return Err(io::Error::other("unexpected sample input")),
    })
}

#[test]
fn runtime_configuration_binds_the_sample_and_adds_a_local_management_account() -> io::Result<()> {
    let configuration = ServerRuntimeConfig::capture(
        "127.0.0.1:18088"
            .parse::<SocketAddr>()
            .map_err(io::Error::other)?,
        "127.0.0.1:15060"
            .parse::<SocketAddr>()
            .map_err(io::Error::other)?,
        sample,
    )?;
    let files: Vec<_> = configuration.files().collect();
    let [(path, bytes)] = files.as_slice() else {
        return Err(io::Error::other("Expected one runtime file"));
    };
    assert_eq!(*path, "config/rusterisk.toml");
    let text = std::str::from_utf8(bytes).map_err(io::Error::other)?;
    let config = rusterisk_config::Config::from_toml(text).map_err(io::Error::other)?;
    assert_eq!(config.http.bind.to_string(), "127.0.0.1:18088");
    assert_eq!(config.transports[0].bind.to_string(), "127.0.0.1:15060");
    assert_eq!(config.users[0].name, "api");
    assert!(config.http_enabled());
    let routes = config
        .phone_routes()
        .ok_or_else(|| io::Error::other("missing phone routes"))?;
    let app = routes
        .app("trial")
        .ok_or_else(|| io::Error::other("missing trial app"))?;
    assert_eq!(app.originate_from, ["101"]);
    assert_eq!(app.destinations, ["102"]);
    assert!(!app.media);
    assert!(routes.app("api").is_none());
    let sample = String::from_utf8(sample(path)?).map_err(io::Error::other)?;
    assert!(text.contains(&sample));
    Ok(())
}

#[test]
fn runtime_configuration_rejects_unbound_public_and_changed_samples() -> io::Result<()> {
    let http: SocketAddr = "127.0.0.1:18088".parse().map_err(io::Error::other)?;
    let sip: SocketAddr = "127.0.0.1:15060".parse().map_err(io::Error::other)?;
    for address in [
        "0.0.0.0:18088",
        "127.0.0.2:18088",
        "127.0.0.1:0",
        "[::1]:18088",
    ] {
        let address = address.parse().map_err(io::Error::other)?;
        assert!(ServerRuntimeConfig::capture(address, sip, sample).is_err());
        assert!(ServerRuntimeConfig::capture(http, address, sample).is_err());
    }
    for variant in 0..4 {
        assert!(ServerRuntimeConfig::capture(http, sip, |path| {
            let mut bytes = sample(path)?;
            if path == "config/rusterisk.toml" {
                bytes = match variant {
                    0 => b"http = \"127.0.0.1:9000\"\n".to_vec(),
                    1 => [
                        bytes.as_slice(),
                        b"\n[management]\nusername = \"another\"\n",
                    ]
                    .concat(),
                    2 => [0xff].to_vec(),
                    _ => vec![b'x'; 65_537],
                };
            }
            Ok(bytes)
        })
        .is_err());
    }
    Ok(())
}
