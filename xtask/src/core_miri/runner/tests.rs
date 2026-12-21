use super::{finish, verify_with, CommandMode};
use crate::{
    core_assurance::CapturedAssurance, core_miri::CapturedCoreMiri, process::ProcessError,
    release_check::SourceInputs,
};
use std::io;
#[path = "tests/fixture.rs"]
mod fixture;
use fixture::{using_fixture, Fault, IMAGE};

#[test]
fn miri_uses_the_existing_source_manifest_and_test_inventory() -> io::Result<()> {
    using_fixture(|fixture| {
        let shared =
            CapturedAssurance::read(&fixture.root.join("crates/core")).map_err(io::Error::other)?;
        let captured = CapturedCoreMiri::read(&fixture.root).map_err(io::Error::other)?;
        assert_eq!(captured.targets(), shared.targets());
        assert_eq!(captured.tests(), shared.tests());
        let plan = crate::core_miri::plan(IMAGE).map_err(io::Error::other)?;
        assert!(plan
            .step(fixture::PHASES[0])
            .arguments
            .iter()
            .any(|argument| argument == IMAGE));
        assert!(fixture.temporary.is_none());
        Ok(())
    })
}

#[test]
fn miri_completion_requires_native_discovery_execution_and_all_cleanup() -> io::Result<()> {
    using_fixture(|fixture| {
        let captured = CapturedCoreMiri::read(&fixture.root).map_err(io::Error::other)?;
        let expected_test_count = captured.tests().len();
        let key = SourceInputs::new(captured.inputs())
            .map_err(io::Error::other)?
            .key();
        fixture.inventory(captured.targets().len(), captured.tests());
        std::fs::write(
            fixture.root.join("crates/core/src/lib.rs"),
            b"concurrent edit",
        )?;
        let checked = verify_with(captured, IMAGE, |command, budget, mode| {
            fixture.perform(command, budget, mode)
        });
        let outcome = finish(checked, Ok(())).map_err(io::Error::other)?;
        assert_eq!(outcome.test_count(), expected_test_count);
        assert_eq!(outcome.image(), IMAGE);
        assert_eq!(
            SourceInputs::new(outcome.inputs())
                .map_err(io::Error::other)?
                .key(),
            key
        );
        assert!(fixture.phases == fixture::PHASES);
        assert!(crate::core_assurance::validate_miri_execution(
            &fixture.report(true)?,
            outcome.inventory()
        )
        .is_ok());
        assert!(!fixture.working()?.exists());
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn each_miri_container_runs_as_the_owner_of_its_results() -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    using_fixture(|fixture| {
        let owner = std::fs::metadata(&fixture.root)?;
        let user = format!("--user={}:{}", owner.uid(), owner.gid());
        let owned = |command: &std::process::Command| {
            command.get_args().nth(1) == Some(std::ffi::OsStr::new(&user))
        };
        let captured = CapturedCoreMiri::read(&fixture.root).map_err(io::Error::other)?;
        fixture.inventory(captured.targets().len(), captured.tests());
        let mut phases = Vec::new();
        let checked = verify_with(captured, IMAGE, |command, budget, mode| {
            phases.push(owned(command));
            fixture.perform(command, budget, mode)
        });
        finish(checked, Ok(())).map_err(io::Error::other)?;
        let plan = crate::core_miri::plan(IMAGE).map_err(io::Error::other)?;
        let mut tools = Vec::new();
        let unanswered = super::tools::capture(&fixture.root, &plan, &mut |command, _, _| {
            tools.push(owned(command));
            Ok(())
        });
        assert!(unanswered.is_err());
        assert_eq!(
            (phases, tools),
            ([true; 3].into(), [false, true, true, true].into())
        );
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn a_tool_query_outlasts_a_slow_container_start() -> io::Result<()> {
    using_fixture(|fixture| {
        let start = std::time::Duration::from_secs(18);
        let plan = crate::core_miri::plan(IMAGE).map_err(io::Error::other)?;
        let state = std::fs::canonicalize(&fixture.root)?;
        let queried = super::tools::capture(&state, &plan, &mut |command, budget, mode| {
            if mode == CommandMode::Cleanup {
                return Ok(());
            }
            let arguments: Vec<_> = command
                .get_args()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect();
            let contained = arguments.first().is_some_and(|argument| argument == "run");
            if contained && budget < start + std::time::Duration::from_secs(1) {
                return Err(ProcessError::Timeout);
            }
            let (name, bytes): (_, &[u8]) = match arguments.last().map(String::as_str) {
                Some("--version") if !contained => ("docker", b"Docker version 29.8.2, build abcdef1\n"),
                Some("--version") => ("miri", b"miri 0.1.0 (8925ea358 2026-08-20)\n"),
                Some("-vV") if arguments.iter().any(|argument| argument == "rustc") => ("rustc", b"rustc 1.95.0-nightly (8925ea358 2026-08-20)\ncommit-hash: 8925ea358a0f265ca61026aadc7ecc506c545cbe\ncommit-date: 2026-08-20\nhost: aarch64-unknown-linux-gnu\nrelease: 1.95.0-nightly\n"),
                Some("-vV") => ("cargo", b"cargo 1.95.0-nightly (0123456 2026-08-19)\ncommit-hash: 0123456789abcdef0123456789abcdef01234567\ncommit-date: 2026-08-19\nhost: aarch64-unknown-linux-gnu\nrelease: 1.95.0-nightly\n"),
                _ => return Err(ProcessError::InvalidOutput),
            };
            std::fs::write(state.join(format!("tools/{name}.stdout.txt")), bytes)?;
            Ok(())
        });
        assert_eq!(queried.map_err(|error| error.to_string()), Ok(()));
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn a_deadline_meets_the_removal_that_docker_already_performs() -> io::Result<()> {
    use std::os::unix::process::ExitStatusExt;
    let primary = "Miri phase miri-setup: process deadline exceeded";
    for (reported, repeated) in [("removing", true), ("dead", false)] {
        using_fixture(|fixture| {
            let captured = CapturedCoreMiri::read(&fixture.root).map_err(io::Error::other)?;
            fixture.inventory(captured.targets().len(), captured.tests());
            let mut cleanups = Vec::new();
            let checked = verify_with(captured, IMAGE, |command, budget, mode| match mode {
                CommandMode::Work => {
                    fixture.perform(command, budget, mode)?;
                    Err(ProcessError::Timeout)
                }
                CommandMode::Cleanup => {
                    let arguments: Vec<_> = command.get_args().filter_map(|a| a.to_str()).collect();
                    cleanups.push(arguments.first().copied().unwrap_or_default().to_owned());
                    if arguments.first() == Some(&"container") {
                        let state = fixture
                            .temporary
                            .as_ref()
                            .ok_or(ProcessError::InvalidOutput)?;
                        let name = arguments.last().ok_or(ProcessError::InvalidOutput)?;
                        let report = state.join("state").join(format!("{name}-inspection.txt"));
                        Ok(std::fs::write(report, reported)?)
                    } else if cleanups == ["rm"] {
                        Err(ProcessError::Status(std::process::ExitStatus::from_raw(
                            256,
                        )))
                    } else {
                        Ok(())
                    }
                }
            });
            let error = finish(checked, Ok(())).err().map(|error| error.to_string());
            let expected = if repeated {
                &["rm", "container", "rm"][..]
            } else {
                &["rm", "container"]
            };
            assert_eq!(
                (error.as_deref() == Some(primary), cleanups),
                (
                    repeated,
                    expected.iter().map(|s| s.to_string()).collect::<Vec<_>>()
                )
            );
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn miri_rejects_missing_native_tests_skips_and_truncated_execution() -> io::Result<()> {
    for fault in [Fault::MissingDiscovery, Fault::Skipped, Fault::Truncated] {
        using_fixture(|fixture| {
            fixture.fault = fault;
            let captured = CapturedCoreMiri::read(&fixture.root).map_err(io::Error::other)?;
            fixture.inventory(captured.targets().len(), captured.tests());
            let checked = verify_with(captured, IMAGE, |command, budget, mode| {
                fixture.perform(command, budget, mode)
            });
            assert!(finish(checked, Ok(())).is_err());
            assert!(!fixture.working()?.exists());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn miri_rejects_changed_original_working_and_normalized_inputs() -> io::Result<()> {
    for fault in [
        Fault::ChangedOriginal,
        Fault::ChangedWorking,
        Fault::ChangedManifest,
        Fault::AddedSource,
    ] {
        using_fixture(|fixture| {
            fixture.fault = fault;
            let captured = CapturedCoreMiri::read(&fixture.root).map_err(io::Error::other)?;
            fixture.inventory(captured.targets().len(), captured.tests());
            let checked = verify_with(captured, IMAGE, |command, budget, mode| {
                fixture.perform(command, budget, mode)
            });
            assert!(finish(checked, Ok(())).is_err());
            assert!(!fixture.working()?.exists());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn miri_capture_rejects_ignored_or_undeclared_source_tests() -> io::Result<()> {
    using_fixture(|fixture| {
        let source = fixture.root.join("crates/core/tests/transitions.rs");
        let original = std::fs::read_to_string(&source)?;
        std::fs::write(
            source,
            original.replacen("#[test]", "#[test]\n#[ignore]", 1),
        )?;
        assert!(CapturedCoreMiri::read(&fixture.root).is_err());
        Ok(())
    })?;
    using_fixture(|fixture| {
        std::fs::write(
            fixture.root.join("crates/core/tests/unlisted.rs"),
            b"#[test]\nfn unlisted() {}\n",
        )?;
        assert!(CapturedCoreMiri::read(&fixture.root).is_err());
        Ok(())
    })
}

#[test]
fn miri_interruption_and_supervisor_errors_never_create_an_outcome() -> io::Result<()> {
    using_fixture(|fixture| {
        fixture.fault = Fault::Interrupted;
        let captured = CapturedCoreMiri::read(&fixture.root).map_err(io::Error::other)?;
        let checked = verify_with(captured, IMAGE, |command, budget, mode| match mode {
            CommandMode::Work => fixture.perform(command, budget, mode),
            CommandMode::Cleanup => {
                fixture.cleanups += 1;
                Err(ProcessError::InvalidOutput)
            }
        });
        let error = finish(checked, Err(ProcessError::Interrupted))
            .err()
            .ok_or_else(|| io::Error::other("interruption completed"))?
            .to_string();
        assert!(error.contains("interrupted"), "{error}");
        assert!(error.contains("cleanup"), "{error}");
        assert_eq!(fixture.cleanups, 1);
        assert!(!fixture.working()?.exists());
        Ok(())
    })?;
    using_fixture(|fixture| {
        let captured = CapturedCoreMiri::read(&fixture.root).map_err(io::Error::other)?;
        fixture.inventory(captured.targets().len(), captured.tests());
        let checked = verify_with(captured, IMAGE, |command, budget, mode| {
            fixture.perform(command, budget, mode)
        });
        assert!(finish(checked, Err(ProcessError::InvalidOutput)).is_err());
        assert!(!fixture.working()?.exists());
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn miri_cleanup_failure_and_linked_native_results_prevent_completion() -> io::Result<()> {
    for fault in [Fault::BlockedCleanup, Fault::LinkedResult] {
        using_fixture(|fixture| {
            fixture.fault = fault;
            let captured = CapturedCoreMiri::read(&fixture.root).map_err(io::Error::other)?;
            fixture.inventory(captured.targets().len(), captured.tests());
            let checked = verify_with(captured, IMAGE, |command, budget, mode| {
                fixture.perform(command, budget, mode)
            });
            assert!(finish(checked, Ok(())).is_err());
            assert_eq!(fixture.working()?.exists(), fault == Fault::BlockedCleanup);
            Ok(())
        })?;
    }
    Ok(())
}
