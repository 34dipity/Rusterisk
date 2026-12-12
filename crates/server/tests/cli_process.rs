use rusterisk_test_support::Wait;
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::process::{Command, Output, Stdio};

#[path = "cli_process/startup.rs"]
mod startup;
#[path = "cli_process/tls_files.rs"]
mod tls_files;

fn run(directory: &Path, arguments: &[&OsStr]) -> Result<Output, io::Error> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rusterisk"))
        .current_dir(directory)
        .args(arguments)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    match rusterisk_test_support::child_exit(&mut child, Wait::Ready) {
        Ok(_) => child.wait_with_output(),
        Err(primary) => {
            if let Err(error) = child.kill() {
                if child.try_wait()?.is_none() {
                    return Err(error);
                }
            }
            let output = child.wait_with_output()?;
            Err(io::Error::new(
                primary.kind(),
                format!(
                    "{primary} with {} output bytes",
                    output.stdout.len() + output.stderr.len()
                ),
            ))
        }
    }
}

#[test]
fn help_version_and_unknown_options_have_stable_process_results() -> Result<(), io::Error> {
    let directory = tempfile::tempdir()?;
    let help = run(
        directory.path(),
        &[OsStr::new("--help"), OsStr::new("--unknown")],
    )?;
    assert!(help.status.success());
    assert!(help.stderr.is_empty());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--config-dir"));
    let version = run(directory.path(), &[OsStr::new("--version")])?;
    assert!(version.status.success());
    assert_eq!(
        version.stdout,
        format!("rusterisk {}\n", env!("CARGO_PKG_VERSION")).as_bytes()
    );
    let unknown = run(directory.path(), &[OsStr::new("--unknown")])?;
    assert_eq!(unknown.status.code(), Some(2));
    assert!(unknown.stdout.is_empty());
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("Unknown option"));
    Ok(())
}

#[test]
fn configuration_validation_does_not_bind_ports_or_start_the_server() -> Result<(), io::Error> {
    let directory = tempfile::tempdir()?;
    let settings = directory.path().join("settings with spaces");
    std::fs::create_dir(&settings)?;
    let occupied = std::net::TcpListener::bind("127.0.0.1:0")?;
    let phone = std::net::UdpSocket::bind("127.0.0.1:0")?;
    let text = format!(
        r#"http = "{}"
sip = "{}"
[management]
username = "desk"
password = "test-password"
[extensions.101]
password = "phone-password"
"#,
        occupied.local_addr()?,
        phone.local_addr()?
    );
    std::fs::write(settings.join("rusterisk.toml"), &text)?;
    let missing = directory.path().join("missing/audio");
    let arguments = [
        OsStr::new("--data-dir"),
        missing.as_os_str(),
        OsStr::new("--check-config"),
        OsStr::new("--config-dir"),
        settings.as_os_str(),
    ];
    let checked = run(directory.path(), &arguments)?;
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert_eq!(checked.stdout, b"Configuration valid.\n");
    assert!(!directory.path().join("missing").try_exists()?);
    std::fs::write(
        settings.join("rusterisk.toml"),
        format!("{text}unexpected = true\n"),
    )?;
    let invalid = run(directory.path(), &arguments)?;
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("rusterisk.toml:8"));
    Ok(())
}

#[test]
fn configuration_inputs_have_the_same_file_diagnostics_on_check_and_startup() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let settings = directory.path().join("config");
    std::fs::create_dir(&settings)?;
    let path = settings.join("rusterisk.toml");
    let check = [OsStr::new("--check-config")];
    std::fs::create_dir(&path)?;
    let invalid = run(directory.path(), &check)?;
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr)
        .contains("rusterisk.toml:0: configuration input must be a regular file"));
    assert_eq!(run(directory.path(), &[])?.stderr, invalid.stderr);
    std::fs::remove_dir(&path)?;
    std::fs::write(path, vec![b' '; 1024 * 1024 + 1])?;
    let oversized = run(directory.path(), &check)?;
    assert_eq!(oversized.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&oversized.stderr).contains("rusterisk.toml:0: file exceeds 1 MiB")
    );
    assert_eq!(run(directory.path(), &[])?.stderr, oversized.stderr);
    Ok(())
}

#[test]
fn explain_shows_authorized_call_paths_without_opening_sockets_or_storage() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let config = directory.path().join("config");
    std::fs::create_dir(&config)?;
    let busy = std::net::UdpSocket::bind("127.0.0.1:0")?;
    let settings = format!(
        r#"
sip = "{}"
[extensions.101]
password = "sample-a"
[extensions.102]
password = "sample-b"
[extensions.103]
password = "sample-c"
[groups.600]
members = ["101", "102"]
busy = "103"
no_answer = "103"
[trunks.gateway]
username = "line"
password = "line-pass"
contact = "sip:line@127.0.0.1:5070"
[applications.reception]
password = "reception-pass"
destinations = ["101", "102"]
[[routes]]
from = ["gateway"]
number = "5550101"
destination = "600"
[[routes]]
from = ["gateway"]
number = "5550100"
application = "reception"
destination = "600"
[[routes]]
from = ["101"]
number = "901"
trunk = "gateway"
send = "5551200"
"#,
        busy.local_addr()?
    );
    let path = config.join("rusterisk.toml");
    std::fs::write(&path, &settings)?;
    let arguments = [OsStr::new("--check-config"), OsStr::new("--explain")];
    let output = run(directory.path(), &arguments)?;
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for expected in [
        "101 -> 102",
        "gateway -> 5550101",
        "gateway -> 5550100",
        "reception",
        "5s",
        "600",
        "101, 102",
        "15s",
        "busy -> 103",
        "no answer -> 103",
        "101 -> 901",
        "5551200",
    ] {
        assert!(report.contains(expected), "missing {expected} in {report}");
    }
    for forbidden in [
        "password",
        "sample-",
        "pass",
        "102 -> 901",
        "Stasis",
        "PJSIP",
    ] {
        assert!(!report.contains(forbidden));
    }
    std::fs::write(path, settings.replace("5551200", "invalid"))?;
    let invalid = run(directory.path(), &arguments)?;
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("rusterisk.toml:"));
    assert!(!directory.path().join("data").exists());
    directory.close()
}

#[test]
fn explain_and_startup_require_the_same_native_configuration() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let config = directory.path().join("config");
    std::fs::create_dir(&config)?;
    for (file, text) in [
        ("http.conf", "[general]\nbindaddr=127.0.0.1\n"),
        ("ari.conf", "[app]\ntype=user\npassword=unused-password\n"),
        ("pjsip.conf", ""),
        ("rtp.conf", ""),
        ("extensions.conf", "[internal]\nexten => 101,1,Hangup()\n"),
    ] {
        std::fs::write(config.join(file), text)?;
    }
    for args in [
        &[OsStr::new("--check-config"), OsStr::new("--explain")][..],
        &[OsStr::new("--check-config")],
        &[],
    ] {
        let rejected = run(directory.path(), args)?;
        assert_eq!(rejected.status.code(), Some(2));
        assert!(rejected.stdout.is_empty());
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("rusterisk.toml:0:"));
    }
    assert!(!directory.path().join("data").try_exists()?);
    Ok(())
}
