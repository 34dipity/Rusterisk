use super::{finish, reserve, verify_with, CommandMode};
use crate::{
    core_assurance::{CapturedAssurance, FieldMutation, Phase},
    core_mutation::CapturedCoreMutation,
    process::ProcessError,
    release_check::SourceInputs,
};
use std::io;
#[path = "tests/fixture.rs"]
pub(super) mod fixture;
use fixture::{using_fixture, Fault, ASSURANCE_TEST_COUNT, IMAGE, PHASES};

#[test]
fn mutation_uses_the_authoritative_source_manifest_and_test_inventory() -> io::Result<()> {
    using_fixture(|fixture| {
        let shared =
            CapturedAssurance::read(&fixture.root.join("crates/core")).map_err(io::Error::other)?;
        let captured = CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
        assert_eq!(captured.targets(), shared.targets());
        assert_eq!(captured.tests(), shared.tests());
        assert_eq!(captured.targets().len(), 28);
        assert_eq!(captured.tests().len(), ASSURANCE_TEST_COUNT);
        let plan = crate::core_mutation::plan(IMAGE).map_err(io::Error::other)?;
        for phase in PHASES {
            assert!(plan
                .step(phase)
                .arguments
                .iter()
                .any(|argument| argument == IMAGE));
        }
        assert!(fixture.temporary.is_none());
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn a_mutation_tool_query_outlasts_a_slow_container_start() -> io::Result<()> {
    using_fixture(|fixture| {
        let start = std::time::Duration::from_secs(18);
        let plan = crate::core_mutation::plan(IMAGE).map_err(io::Error::other)?;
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
                Some("--version") => ("mutants", b"cargo-mutants 27.1.0\n"),
                Some("-vV") if arguments.iter().any(|argument| argument == "rustc") => ("rustc", b"rustc 1.95.0-nightly (8925ea358 2026-08-20)\nrelease: 1.95.0-nightly\ncommit-hash: 8925ea358a0f265ca61026aadc7ecc506c545cbe\nhost: aarch64-unknown-linux-gnu\n"),
                Some("-vV") => ("cargo", b"cargo 1.95.0-nightly (0123456 2026-08-19)\nrelease: 1.95.0-nightly\ncommit-hash: 0123456789abcdef0123456789abcdef01234567\nhost: aarch64-unknown-linux-gnu\n"),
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
fn a_mutation_tool_query_deadline_meets_the_removal_that_docker_already_performs() -> io::Result<()>
{
    use std::os::unix::process::ExitStatusExt;
    for (reported, repeated) in [("removing", true), ("dead", false)] {
        using_fixture(|fixture| {
            let plan = crate::core_mutation::plan(IMAGE).map_err(io::Error::other)?;
            let state = std::fs::canonicalize(&fixture.root)?;
            let mut cleanups = Vec::new();
            let queried =
                super::tools::capture(&state, &plan, &mut |command, _, mode| match mode {
                    CommandMode::Work if command.get_args().next() == Some("run".as_ref()) => {
                        Err(ProcessError::Timeout)
                    }
                    CommandMode::Work => Ok(()),
                    CommandMode::Cleanup => {
                        let arguments: Vec<_> =
                            command.get_args().filter_map(|a| a.to_str()).collect();
                        cleanups.push(arguments.first().copied().unwrap_or_default().to_owned());
                        if arguments.first() == Some(&"container") {
                            let name = arguments.last().ok_or(ProcessError::InvalidOutput)?;
                            let report = state.join(format!("{name}-inspection.txt"));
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
            let error = queried.err().map(|error| error.to_string());
            let expected = if repeated {
                &["rm", "container", "rm"][..]
            } else {
                &["rm", "container"]
            };
            assert_eq!(
                (
                    error.as_deref() == Some("process deadline exceeded"),
                    cleanups
                ),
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

#[cfg(unix)]
#[test]
fn a_mutation_deadline_meets_the_removal_that_docker_already_performs() -> io::Result<()> {
    use std::os::unix::process::ExitStatusExt;
    let primary = "mutation phase mutation-inventory: process deadline exceeded";
    for (reported, repeated) in [("removing", true), ("dead", false)] {
        using_fixture(|fixture| {
            let capture = CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
            fixture.inventory(capture.targets().len(), capture.tests());
            let mut cleanups = Vec::new();
            let checked = verify_with(capture, IMAGE, |command, budget, mode| match mode {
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
fn mutation_completion_requires_generated_and_both_supplementary_native_results() -> io::Result<()>
{
    using_fixture(|fixture| {
        let capture = CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
        let key = SourceInputs::new(capture.inputs())
            .map_err(io::Error::other)?
            .key();
        fixture.inventory(capture.targets().len(), capture.tests());
        std::fs::write(fixture.root.join("crates/core/src/lib.rs"), b"live edit")?;
        let checked = verify_with(capture, IMAGE, |command, budget, mode| {
            fixture.perform(command, budget, mode)
        });
        let outcome = finish(checked, Ok(())).map_err(io::Error::other)?;
        assert_eq!(outcome.image(), IMAGE);
        assert_eq!(outcome.test_count(), ASSURANCE_TEST_COUNT);
        assert_eq!(
            SourceInputs::new(outcome.inputs())
                .map_err(io::Error::other)?
                .key(),
            key
        );
        assert!(fixture.phases == PHASES);
        assert!(!fixture.working()?.exists());
        assert!(crate::core_assurance::validate_mutation_outcomes(
            &fixture::campaign(Fault::None)?,
            outcome.inventory()
        )
        .is_err());
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn each_mutation_container_runs_as_the_owner_of_its_results() -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    using_fixture(|fixture| {
        let owner = std::fs::metadata(&fixture.root)?;
        let user = format!("--user={}:{}", owner.uid(), owner.gid());
        let owned = |command: &std::process::Command| {
            command.get_args().nth(1) == Some(std::ffi::OsStr::new(&user))
        };
        let captured = CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
        fixture.inventory(captured.targets().len(), captured.tests());
        let mut phases = Vec::new();
        let checked = verify_with(captured, IMAGE, |command, budget, mode| {
            phases.push(owned(command));
            fixture.perform(command, budget, mode)
        });
        finish(checked, Ok(())).map_err(io::Error::other)?;
        let plan = crate::core_mutation::plan(IMAGE).map_err(io::Error::other)?;
        let mut tools = Vec::new();
        let unanswered = super::tools::capture(&fixture.root, &plan, &mut |command, _, _| {
            tools.push(owned(command));
            Ok(())
        });
        assert!(unanswered.is_err());
        assert_eq!(
            (phases, tools),
            ([true; 6].into(), [false, true, true, true].into())
        );
        Ok(())
    })
}

#[test]
fn mutation_rejects_missing_changed_truncated_and_incomplete_generated_results() -> io::Result<()> {
    for fault in [
        Fault::MissingInventory,
        Fault::MissingCampaign,
        Fault::ChangedInventory,
        Fault::TruncatedCampaign,
        Fault::Missed,
        Fault::Timeout,
        Fault::WrongVersion,
        Fault::OversizedCampaign,
    ] {
        using_fixture(|fixture| {
            fixture.fault = fault;
            let capture = CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
            fixture.inventory(capture.targets().len(), capture.tests());
            let checked = verify_with(capture, IMAGE, |command, budget, mode| {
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
fn mutation_requires_each_supplement_to_build_and_reject_complete_tests_with_exit101(
) -> io::Result<()> {
    for mutation in FieldMutation::ALL {
        for fault in [
            Fault::FailedBuild(mutation),
            Fault::Survived(mutation),
            Fault::WrongExit(mutation),
            Fault::MissingTests(mutation),
            Fault::SkippedTests(mutation),
            Fault::TruncatedTests(mutation),
        ] {
            using_fixture(|fixture| {
                fixture.fault = fault;
                let capture =
                    CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
                fixture.inventory(capture.targets().len(), capture.tests());
                let checked = verify_with(capture, IMAGE, |command, budget, mode| {
                    fixture.perform(command, budget, mode)
                });
                assert!(finish(checked, Ok(())).is_err());
                assert!(!fixture.working()?.exists());
                if fault == Fault::FailedBuild(mutation) {
                    assert!(!fixture.phases.contains(&Phase::FieldTests(mutation)));
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[test]
fn mutation_rejects_changed_original_normalized_and_field_trees() -> io::Result<()> {
    for fault in [
        Fault::ChangedOriginal,
        Fault::ChangedWorking,
        Fault::ChangedManifest,
        Fault::ChangedField(FieldMutation::TerminalState),
        Fault::ChangedField(FieldMutation::ConnectionClaim),
        Fault::ChangedPriorField,
    ] {
        using_fixture(|fixture| {
            fixture.fault = fault;
            let capture = CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
            fixture.inventory(capture.targets().len(), capture.tests());
            let checked = verify_with(capture, IMAGE, |command, budget, mode| {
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
fn mutation_interruptions_own_each_container_and_preserve_cleanup_failures() -> io::Result<()> {
    for phase in PHASES {
        using_fixture(|fixture| {
            fixture.fault = Fault::Interrupted(phase);
            let capture = CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
            fixture.inventory(capture.targets().len(), capture.tests());
            let checked = verify_with(capture, IMAGE, |command, budget, mode| match mode {
                CommandMode::Work => fixture.perform(command, budget, mode),
                CommandMode::Cleanup => {
                    assert_eq!(budget.as_secs(), 30);
                    let args: Vec<_> = command.get_args().collect();
                    let name = if phase == Phase::Mutations {
                        assert_eq!(args.len(), 4);
                        assert_eq!(args[2], "--volumes");
                        args[3]
                    } else {
                        assert_eq!(args.len(), 3);
                        args[2]
                    };
                    assert_eq!(args[0], "rm");
                    assert_eq!(args[1], "--force");
                    assert!(name.to_string_lossy().ends_with(phase.label()));
                    fixture.cleanups += 1;
                    Err(ProcessError::InvalidOutput)
                }
            });
            let error = finish(checked, Err(ProcessError::Interrupted))
                .err()
                .ok_or_else(|| io::Error::other("interrupted mutation completed"))?
                .to_string();
            assert!(error.contains("interrupted"), "{error}");
            assert!(error.contains("cleanup"), "{error}");
            assert_eq!(fixture.cleanups, 1);
            assert!(!fixture.working()?.exists());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn mutation_supervisor_failure_and_invalid_images_never_create_outcomes() -> io::Result<()> {
    using_fixture(|fixture| {
        let capture = CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
        fixture.inventory(capture.targets().len(), capture.tests());
        let checked = verify_with(capture, IMAGE, |command, budget, mode| {
            fixture.perform(command, budget, mode)
        });
        assert!(finish(checked, Err(ProcessError::InvalidOutput)).is_err());
        assert!(!fixture.working()?.exists());
        Ok(())
    })?;
    using_fixture(|fixture| {
        let capture = CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
        assert!(finish(
            verify_with(capture, "mutable:tag", |command, budget, mode| {
                fixture.perform(command, budget, mode)
            }),
            Ok(())
        )
        .is_err());
        assert!(fixture.phases.is_empty());
        assert!(fixture.temporary.is_none());
        Ok(())
    })
}

#[test]
fn mutation_reservation_preserves_existing_owned_names_and_bounds_attempts() -> io::Result<()> {
    using_fixture(|fixture| {
        let mut directories = Vec::new();
        for attempt in 0..32 {
            let (identity, directory) =
                reserve(&fixture.root, "reservation").map_err(io::Error::other)?;
            assert_eq!(
                identity,
                if attempt == 0 {
                    "reservation".to_owned()
                } else {
                    format!("reservation-{attempt}")
                }
            );
            std::fs::write(directory.join("sentinel"), b"owned")?;
            directories.push(directory);
        }
        assert!(reserve(&fixture.root, "reservation").is_err());
        for directory in directories {
            assert_eq!(std::fs::read(directory.join("sentinel"))?, b"owned");
        }
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn mutation_rejects_linked_native_files_directories_and_failed_temp_cleanup() -> io::Result<()> {
    for fault in [
        Fault::LinkedCampaign,
        Fault::LinkedResultsDirectory,
        Fault::BlockedCleanup,
    ] {
        using_fixture(|fixture| {
            fixture.fault = fault;
            let capture = CapturedCoreMutation::read(&fixture.root).map_err(io::Error::other)?;
            fixture.inventory(capture.targets().len(), capture.tests());
            let checked = verify_with(capture, IMAGE, |command, budget, mode| {
                fixture.perform(command, budget, mode)
            });
            assert!(finish(checked, Ok(())).is_err());
            assert_eq!(fixture.working()?.exists(), fault == Fault::BlockedCleanup);
            Ok(())
        })?;
    }
    Ok(())
}
