use rusterisk_config::{Config, ConfigError};
use std::io;

const MEBIBYTE: usize = 1024 * 1024;

/// Ends with the setting that a shortened read would damage.
fn settings_of(length: usize) -> String {
    let phone = "\n[extensions.101]\npassword='sample'";
    format!("#{}{phone}", "x".repeat(length - 1 - phone.len()))
}

#[test]
fn a_settings_file_can_have_one_mebibyte() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let file = directory.path().join("rusterisk.toml");
    let exact = settings_of(MEBIBYTE);
    std::fs::write(&file, &exact)?;
    for loaded in [Config::load(directory.path()), Config::from_toml(&exact)] {
        let config = loaded.map_err(io::Error::other)?;
        assert_eq!(config.auth[0].password.expose(), "sample");
    }
    let longer = settings_of(MEBIBYTE + 1);
    std::fs::write(&file, &longer)?;
    for refused in [Config::load(directory.path()), Config::from_toml(&longer)] {
        assert!(
            matches!(&refused, Err(error) if error.reason == "file exceeds 1 MiB"),
            "{refused:?}"
        );
    }
    directory.close()
}

/// Builds an origin with the given length from labels of at most 63 bytes.
fn origin(length: usize) -> String {
    let mut name = "https://".to_owned();
    while name.len() + 64 < length {
        name.push_str(&"a".repeat(62));
        name.push('.');
    }
    name.push_str(&"b".repeat(length - name.len()));
    name
}

fn browser(origins: &[String]) -> Result<Config, ConfigError> {
    Config::from_toml(&format!(
        "origins={origins:?}\n[extensions.101]\nwebrtc=true\npassword='sample'"
    ))
}

#[test]
fn an_origin_can_have_256_bytes() -> Result<(), ConfigError> {
    let longest = origin(256);
    assert_eq!(browser(std::slice::from_ref(&longest))?.origins, [longest]);
    let refused = browser(&[origin(257)]);
    assert!(
        matches!(&refused, Err(error) if error.line == 1
            && error.reason == "expected an exact secure or loopback origin"),
        "{refused:?}"
    );
    Ok(())
}

#[test]
fn all_origins_together_can_have_4096_bytes() -> Result<(), ConfigError> {
    let full: Vec<_> = std::iter::repeat_n(origin(256), 16).collect();
    assert_eq!(browser(&full)?.origins.len(), 16);
    let refused = browser(&[full, Vec::from([origin(16)])].concat());
    assert!(
        matches!(&refused, Err(error) if error.reason == "list exceeds its byte capacity"),
        "{refused:?}"
    );
    Ok(())
}
