use super::reserve_directory;
use std::io;

#[cfg(unix)]
#[test]
fn a_native_deadline_meets_the_removal_that_docker_already_performs() -> io::Result<()> {
    use super::{super::Phase, CommandMode, NativeSanitizerPlan};
    use crate::process::ProcessError;
    use std::os::unix::process::ExitStatusExt;
    for (reported, repeated) in [("removing", true), ("dead", false)] {
        let directory = tempfile::tempdir()?;
        let path = |name: &str| directory.path().join(name).to_string_lossy().into_owned();
        let image = format!("sha256:{}", "0".repeat(64));
        let plan = NativeSanitizerPlan::new("fixture", &path("source"), &path("state"), &image)?;
        std::fs::create_dir(path("state"))?;
        let mut cleanups = Vec::new();
        let result = super::phase(
            &plan,
            Phase::Fetch,
            directory.path(),
            directory.path(),
            &mut [None; 2],
            &mut |command, _, mode| match mode {
                CommandMode::Work => Err(ProcessError::Timeout),
                CommandMode::Cleanup => {
                    let arguments: Vec<_> = command.get_args().filter_map(|a| a.to_str()).collect();
                    cleanups.push(arguments.first().copied().unwrap_or_default().to_owned());
                    if arguments.first() == Some(&"container") {
                        let name = arguments.last().ok_or(ProcessError::InvalidOutput)?;
                        let report = format!("{}/{name}-inspection.txt", path("state"));
                        Ok(std::fs::write(report, reported)?)
                    } else if cleanups == ["rm"] {
                        Err(ProcessError::Status(std::process::ExitStatus::from_raw(
                            256,
                        )))
                    } else {
                        Ok(())
                    }
                }
            },
        );
        let primary = result.map_err(|error| error.to_string())
            == Err("native fetch: process deadline exceeded".to_owned());
        let expected = if repeated {
            &["rm", "container", "rm"][..]
        } else {
            &["rm", "container"]
        };
        assert_eq!(
            (primary, cleanups),
            (
                repeated,
                expected.iter().map(|s| s.to_string()).collect::<Vec<_>>()
            )
        );
    }
    Ok(())
}

#[test]
fn native_directory_reservations_preserve_collisions_and_refuse_exhaustion() -> io::Result<()> {
    let root = crate::fixture_directory::reserve("native-reservation")?;
    let operation = (|| {
        let foreign = root.join("rusterisk-native-sanitizers-fixture");
        std::fs::create_dir(&foreign)?;
        std::fs::write(foreign.join("foreign"), b"keep")?;
        let (identity, directory) = reserve_directory(&root, "fixture")?;
        assert_eq!(identity, "fixture-1");
        assert_ne!(directory, foreign);
        assert_eq!(std::fs::read(foreign.join("foreign"))?, b"keep");
        for attempt in 2..32 {
            std::fs::create_dir(
                root.join(format!("rusterisk-native-sanitizers-fixture-{attempt}")),
            )?;
        }
        assert!(
            matches!(reserve_directory(&root,"fixture"),Err(error) if error.kind()==io::ErrorKind::AlreadyExists)
        );
        assert_eq!(
            std::fs::read_dir(&root)?
                .collect::<io::Result<Vec<_>>>()?
                .len(),
            32
        );
        assert_eq!(std::fs::read(foreign.join("foreign"))?, b"keep");
        Ok(())
    })();
    match (operation, std::fs::remove_dir_all(root)) {
        (result, Ok(())) => result,
        (Ok(()), Err(error)) => Err(error),
        (Err(operation), Err(cleanup)) => Err(io::Error::other(format!(
            "{operation}; native reservation fixture cleanup failed: {cleanup}"
        ))),
    }
}
