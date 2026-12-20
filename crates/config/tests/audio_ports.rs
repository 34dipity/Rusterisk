use rusterisk_config::{Config, ConfigError, Reload};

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

#[test]
fn an_unusable_audio_port_range_names_its_line() {
    for range in [
        "{ first = 1022, last = 2000 }",
        "{ first = 10001, last = 10100 }",
        "{ first = 10000, last = 10000 }",
        "{ first = 10100, last = 10000 }",
    ] {
        let error = ports(&format!(
            "sip = \"127.0.0.1:5060\"\naudio_ports = {range}\n"
        ))
        .err();
        assert_eq!(
            error.map(|error| (error.file, error.line, error.reason)),
            Some((
                "rusterisk.toml".to_owned(),
                2,
                "use an even first port from 1024 and a larger last port".to_owned()
            )),
            "{range}"
        );
    }
}

#[test]
fn a_changed_audio_port_range_needs_a_restart() -> Result<(), ConfigError> {
    let current = settings("audio_ports = { first = 10000, last = 10099 }\n")?;
    for (top, expected) in [
        (
            "audio_ports = { first = 10000, last = 10099 }\n",
            Reload::Apply,
        ),
        (
            "audio_ports = { first = 10000, last = 10199 }\n",
            Reload::RestartRequired,
        ),
        (
            "audio_ports = { first = 10002, last = 10099 }\n",
            Reload::RestartRequired,
        ),
        ("", Reload::RestartRequired),
    ] {
        assert_eq!(current.reload(&settings(top)?), expected, "{top}");
    }
    Ok(())
}
