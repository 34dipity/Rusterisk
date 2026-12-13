use super::run;
use std::{
    ffi::OsStr,
    fs, io,
    net::{TcpListener, UdpSocket},
    path::Path,
};

#[derive(Clone, Copy)]
enum Settings {
    Http,
    Phone,
    MissingDirectory,
}

impl Settings {
    const fn position(self) -> (&'static str, usize) {
        match self {
            Self::Http => ("rusterisk.toml", 1),
            Self::Phone => ("rusterisk.toml", 5),
            Self::MissingDirectory => ("rusterisk.toml", 0),
        }
    }
}

fn verify(condition: bool, message: impl std::fmt::Display) -> io::Result<()> {
    condition
        .then_some(())
        .ok_or_else(|| io::Error::other(message.to_string()))
}

fn combine<T>(primary: io::Result<T>, cleanup: io::Result<()>) -> io::Result<T> {
    match (primary, cleanup) {
        (primary, Ok(())) => primary,
        (Ok(_), Err(error)) => Err(error),
        (Err(primary), Err(cleanup)) => Err(io::Error::other(format!(
            "{primary}; startup fixture cleanup failed: {cleanup}"
        ))),
    }
}

fn absent(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(io::Error::other(format!(
            "Invalid startup created {}",
            path.display()
        ))),
    }
}

fn check(root: &Path, settings: Settings) -> io::Result<()> {
    let selected = root.join("settings with spaces");
    let data = root.join("data");
    let http = TcpListener::bind("127.0.0.1:0")?;
    let sip = UdpSocket::bind("127.0.0.1:0")?;
    let http_address = http.local_addr()?;
    let sip_address = sip.local_addr()?;
    let primary = (|| {
        let mut source = format!("http = \"{http_address}\"\nsip = \"{sip_address}\"\n[extensions.101]\npassword = \"startup-private-password\"\n");
        match settings {
            Settings::Http => source = source.replace(&http_address.to_string(), "invalid"),
            Settings::Phone => source.push_str("unexpected = true\n"),
            Settings::MissingDirectory => absent(&selected)?,
        }
        if !matches!(settings, Settings::MissingDirectory) {
            fs::create_dir(&selected)?;
            fs::write(selected.join("rusterisk.toml"), source)?;
        }
        let rejected = run(
            root,
            &[
                OsStr::new("--config-dir"),
                selected.as_os_str(),
                OsStr::new("--data-dir"),
                data.as_os_str(),
            ],
        )?;
        verify(
            rejected.stderr.len() <= 8192,
            "Startup diagnostic exceeded capacity",
        )?;
        let diagnostic = std::str::from_utf8(&rejected.stderr).map_err(io::Error::other)?;
        verify(
            !diagnostic.contains("startup-private-password"),
            "Startup diagnostic disclosed a configured password",
        )?;
        verify(
            rejected.status.code() == Some(2) && rejected.stdout.is_empty(),
            format!(
                "Run settings rejection changed its exit result: {}; {diagnostic}",
                rejected.status
            ),
        )?;
        let (file, line) = settings.position();
        let prefix = format!("rusterisk: {file}:{line}: ");
        verify(
            diagnostic
                .strip_prefix(&prefix)
                .is_some_and(|reason| !reason.trim().is_empty()),
            format!("Run settings rejection lost its position or reason: {diagnostic}"),
        )?;
        match settings {
            Settings::Http | Settings::Phone => verify(
                diagnostic.contains("invalid TOML or unsupported setting"),
                "Run settings rejection lost its parser reason",
            ),
            Settings::MissingDirectory => absent(&selected),
        }
    })();
    let result = combine(primary, absent(&data));
    combine(
        result,
        rusterisk_storage::Store::open(&data)
            .map(drop)
            .map_err(io::Error::other),
    )
}

fn fixture(settings: Settings) -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let result = check(directory.path(), settings);
    combine(result, directory.close())
}

#[test]
fn run_rejects_malformed_http_and_phone_settings_before_opening_storage() -> io::Result<()> {
    for settings in [Settings::Http, Settings::Phone] {
        fixture(settings)?;
    }
    Ok(())
}

#[test]
fn run_reports_the_missing_configuration_file_without_opening_storage() -> io::Result<()> {
    fixture(Settings::MissingDirectory)
}
