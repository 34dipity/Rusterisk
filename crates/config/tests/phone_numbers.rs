use rusterisk_config::{Config, ConfigError, Reload};
use std::io;

const PHONES: &str = r#"
[extensions.101]
password = "sample-a"
[extensions.102]
password = "sample-b"
"#;

fn read(text: &str) -> io::Result<Result<Config, ConfigError>> {
    let directory = tempfile::tempdir()?;
    std::fs::write(directory.path().join("rusterisk.toml"), text)?;
    let result = Config::load(directory.path());
    directory.close()?;
    Ok(result)
}

#[test]
fn two_numbers_need_only_passwords_and_no_control_service() -> io::Result<()> {
    let config = read(PHONES)?.map_err(io::Error::other)?;
    config.validate_runtime().map_err(io::Error::other)?;
    assert_eq!(config.endpoints.len(), 2);
    assert_eq!(config.auth[0].username, "101");
    assert_eq!(config.aors[1].name, "102");
    assert!(config.users.is_empty());
    assert!(!format!("{config:?}").contains("sample-"));
    let changed = read(&PHONES.replace("sample-b", "changed"))?.map_err(io::Error::other)?;
    assert_eq!(config.reload(&changed), Reload::Apply);
    let moved = read(&format!("sip = \"127.0.0.1:5070\"\n{PHONES}"))?.map_err(io::Error::other)?;
    assert_eq!(config.reload(&moved), Reload::RestartRequired);
    Ok(())
}
