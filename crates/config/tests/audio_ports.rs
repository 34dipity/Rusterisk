use rusterisk_config::{Config, ConfigError};

const PHONES: &str = r#"
[extensions.101]
password = "sample-a"
"#;

fn settings(top: &str) -> Result<Config, ConfigError> {
    Config::from_toml(&format!("{top}{PHONES}"))
}

fn ports(top: &str) -> Result<(u16, u16), ConfigError> {
    settings(top).map(|config| (config.rtp.start, config.rtp.end))
}

#[test]
fn phones_exchange_audio_on_the_chosen_ports() -> Result<(), ConfigError> {
    assert_eq!(ports("")?, (10000, 20000));
    assert_eq!(
        ports("audio_ports = { first = 16100, last = 16199 }\n")?,
        (16100, 16199)
    );
    Ok(())
}
