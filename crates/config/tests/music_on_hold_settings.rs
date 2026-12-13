use rusterisk_config::{ConfigError, MusicOnHold};

#[test]
fn playback_directories_preserve_order_and_reject_ambiguous_names() -> Result<(), ConfigError> {
    let parsed = MusicOnHold::from_directories(&[
        ("Default", "Music/Customer_A-1.2"),
        ("Other", "Music/Other"),
    ])?;
    let classes = parsed.classes();
    assert_eq!(classes.len(), 2);
    assert_eq!(classes[0].name().as_str(), "Default");
    assert_eq!(classes[0].directory().as_str(), "Music/Customer_A-1.2");
    assert_eq!(classes[1].directory_line(), 2);
    assert_eq!(parsed.class("dEfAuLt"), Some(&classes[0]));
    assert!(parsed.class("missing").is_none());
    refuses(
        MusicOnHold::from_directories(&[("default", "a"), ("DEFAULT", "b")]),
        2,
        "duplicate",
    )?;
    refuses(MusicOnHold::from_directories(&[("", "a")]), 1, "class name")?;
    refuses(
        MusicOnHold::from_directories(&[("default", "")]),
        1,
        "directory",
    )?;
    Ok(())
}

fn music(directory: impl AsRef<str>) -> Result<MusicOnHold, ConfigError> {
    MusicOnHold::from_directories(&[("default", directory.as_ref())])
}

#[test]
fn directories_require_normal_relative_components() -> Result<(), ConfigError> {
    for directory in [
        "/",
        "/moh",
        ".",
        "..",
        "./moh",
        "../moh",
        "moh/.",
        "moh/..",
        "moh//other",
        "moh/",
        "\\moh",
        "moh\\other",
        "C:/moh",
        "moh:other",
        "moh\tother",
        "moh/\0other",
    ] {
        refuses(music(directory), 1, "directory")?;
    }
    for directory in ["Music/Customer Hold", ".music/音楽"] {
        let config = music(directory)?;
        assert_eq!(config.classes()[0].directory().as_str(), directory);
    }
    Ok(())
}

#[test]
fn directory_components_refuse_windows_reserved_characters() -> Result<(), ConfigError> {
    for character in ['<', '>', ':', '"', '\\', '|', '?', '*'] {
        refuses(music(format!("moh/a{character}b")), 1, "directory")?;
    }
    Ok(())
}

#[test]
fn directory_components_refuse_trailing_ascii_spaces_and_periods() -> Result<(), ConfigError> {
    for directory in ["moh/child.", "moh/child./next", "moh/child /next"] {
        refuses(music(directory), 1, "directory")?;
    }
    Ok(())
}

#[test]
fn directory_components_refuse_reserved_device_names_with_extensions() -> Result<(), ConfigError> {
    for device in ["CON", "pRn", "AuX", "nul"] {
        for suffix in ["", ".txt", ".tar.gz"] {
            for directory in [
                format!("moh/{device}{suffix}"),
                format!("{device}{suffix}/moh"),
            ] {
                refuses(music(&directory), 1, "directory")?;
            }
        }
    }
    for prefix in ["COM", "lpt"] {
        for digit in ["1", "2", "3", "4", "5", "6", "7", "8", "9", "¹", "²", "³"] {
            for suffix in ["", ".files"] {
                refuses(
                    music(format!("moh/{prefix}{digit}{suffix}/child")),
                    1,
                    "directory",
                )?;
            }
        }
    }
    Ok(())
}

#[test]
fn portable_components_preserve_unicode_internal_spaces_and_nondevice_names(
) -> Result<(), ConfigError> {
    for component in [
        ".music",
        "音楽",
        "Customer Hold",
        "Customer\u{a0}Hold",
        "COM0",
        "COM10",
        "LPT0",
        "LPT10",
        "COM⁴",
        "CONifer",
        "AUXiliary",
        "NUL-name",
        "COM¹-name",
    ] {
        let directory = format!("Music/{component}/MixedCase");
        let config = music(&directory)?;
        assert_eq!(config.classes()[0].directory().as_str(), directory);
    }
    Ok(())
}

#[test]
fn class_and_directory_byte_limits_include_the_exact_boundary() -> Result<(), ConfigError> {
    let name = "n".repeat(79);
    let config = MusicOnHold::from_directories(&[(&name, "moh")])?;
    assert_eq!(config.classes()[0].name().as_str(), name);
    refuses(
        MusicOnHold::from_directories(&[(&"n".repeat(80), "moh")]),
        1,
        "class name",
    )?;
    for directory in ["d".repeat(255), "音".repeat(85)] {
        let config = music(&directory)?;
        assert_eq!(config.classes()[0].directory().as_str(), directory);
    }
    for directory in ["d".repeat(256), "音".repeat(86)] {
        refuses(music(&directory), 1, "directory")?;
    }
    Ok(())
}

#[test]
fn music_playlists_have_a_fixed_capacity() -> Result<(), ConfigError> {
    let names: Vec<_> = (0..33).map(|index| format!("class-{index}")).collect();
    let entries: Vec<_> = names.iter().map(|name| (name.as_str(), "moh")).collect();
    assert_eq!(
        MusicOnHold::from_directories(&entries[..32])?
            .classes()
            .len(),
        32
    );
    refuses(MusicOnHold::from_directories(&entries), 33, "32")
}

fn refuses(
    result: Result<MusicOnHold, ConfigError>,
    line: usize,
    reason: &str,
) -> Result<(), ConfigError> {
    match result {
        Ok(_) => Err(fixture_error(format!(
            "Expected music:{line} refusal containing {reason}"
        ))),
        Err(error) => {
            assert_eq!(error.file, "music");
            assert_eq!(error.line, line, "{error}");
            assert!(error.reason.contains(reason), "{error}");
            Ok(())
        }
    }
}

fn fixture_error(error: impl std::fmt::Display) -> ConfigError {
    ConfigError {
        file: "music fixture".into(),
        line: 0,
        reason: error.to_string(),
    }
}
