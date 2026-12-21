use super::{finish, verify_with, CapturedCoreProofs, CommandMode};
use crate::{
    core_proofs::{ProofError, ProofSuite, HARNESSES},
    process::ProcessError,
    release_check::SourceInputs,
};
use std::io;
mod artifacts;
pub(crate) mod fixture;
use fixture::{using_fixture, Fault, IMAGE};

#[test]
fn the_core_root_must_run_the_checked_proofs_module() -> io::Result<()> {
    using_fixture(|fixture| {
        let path = fixture.root.join("crates/core/src/lib.rs");
        let source = std::fs::read_to_string(&path)?;
        let module = "#[cfg(kani)]\nmod proofs;";
        for replacement in [
            "#[cfg(kani)]\n#[path = \"alternate.rs\"]\nmod proofs;",
            "#[cfg(kani)]\nmod proofs {}",
            "#[cfg(test)]\nmod proofs;",
            "",
        ] {
            let changed = source.replace(module, replacement);
            assert_ne!(changed, source);
            std::fs::write(&path, changed)?;
            assert!(
                matches!(
                    CapturedCoreProofs::read(&fixture.root),
                    Err(ProofError::Harnesses)
                ),
                "{replacement}"
            );
        }
        Ok(())
    })
}

#[test]
fn the_next_container_gets_only_whole_seconds_left_before_the_shared_deadline(
) -> Result<(), ProofError> {
    use std::time::Duration;
    let results = std::env::temp_dir();
    let results = results.to_str().ok_or(ProofError::Plan)?;
    let plan = super::CoreProofPlan::new("fixture", "/source", results, IMAGE)?;
    for (spent_ms, remaining) in [
        (0, 510),
        (390_000, 510),
        (390_001, 509),
        (408_250, 491),
        (450_000, 450),
        (510_000, 390),
        (879_000, 21),
        (879_001, 0),
        (900_000, 0),
        (u64::MAX, 0),
    ] {
        let elapsed = Duration::from_millis(spent_ms);
        let mut launched = false;
        let result = super::perform_suite(
            &plan,
            ProofSuite::Phone,
            elapsed,
            &mut |command, budget, mode| {
                assert!(matches!(mode, CommandMode::Work));
                assert!(!launched);
                launched = true;
                assert_eq!(budget, Duration::from_secs(remaining));
                assert!(elapsed + budget <= Duration::from_secs(900));
                let inner = format!("{}s", remaining - 20);
                assert!(command.get_args().any(|arg| arg == inner.as_str()));
                Ok(())
            },
        );
        if remaining == 0 {
            assert!(matches!(
                result,
                Err(ProofError::Process(ProcessError::Timeout))
            ));
            assert!(!launched);
        } else {
            result?;
            assert!(launched);
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_proof_deadline_meets_the_removal_that_docker_already_performs() -> Result<(), ProofError> {
    use std::{os::unix::process::ExitStatusExt, time::Duration};
    for (reported, repeated) in [("removing", true), ("dead", false)] {
        let directory = tempfile::tempdir()?;
        let results = directory.path().to_str().ok_or(ProofError::Plan)?;
        let plan = super::CoreProofPlan::new("fixture", "/source", results, IMAGE)?;
        let mut cleanups = Vec::new();
        let result = super::perform_suite(
            &plan,
            ProofSuite::Phone,
            Duration::ZERO,
            &mut |command, _, mode| match mode {
                CommandMode::Work => Err(ProcessError::Timeout),
                CommandMode::Cleanup => {
                    let arguments: Vec<_> = command.get_args().filter_map(|a| a.to_str()).collect();
                    cleanups.push(arguments.first().copied().unwrap_or_default().to_owned());
                    if arguments.first() == Some(&"container") {
                        let name = arguments.last().ok_or(ProcessError::InvalidOutput)?;
                        let report = directory.path().join(format!("{name}-inspection.txt"));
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
        let primary =
            result.map_err(|error| error.to_string()) == Err(ProcessError::Timeout.to_string());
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

#[cfg(unix)]
#[test]
fn each_proof_container_runs_as_the_owner_of_its_results() -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    using_fixture(|fixture| {
        let owner = std::fs::metadata(&fixture.root)?;
        let user = format!("--user={}:{}", owner.uid(), owner.gid());
        let captured = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        let mut owned = Vec::new();
        let checked = verify_with(captured, IMAGE, |command, budget, mode| {
            owned.push(command.get_args().nth(1) == Some(std::ffi::OsStr::new(&user)));
            fixture.perform(command, budget, mode)
        });
        finish(checked, Ok(())).map_err(io::Error::other)?;
        assert_eq!(owned, ProofSuite::ALL.map(|_| true));
        Ok(())
    })
}

#[test]
fn unsupported_kani_references_report_the_first_token_in_the_core_source() -> io::Result<()> {
    using_fixture(|fixture| {
        let relative = "crates/core/src/digit_admission.rs";
        let path = fixture.root.join(relative);
        let source = std::fs::read_to_string(&path)?;
        let line = source.trim_end().lines().count() + 1;
        for (extra, column) in [
            ("#[cfg(any(test, kani))]\nimpl DtmfToken {}", 17),
            (
                "#[cfg_attr(any(test, kani), derive(PartialEq))]\nstruct Probe;",
                22,
            ),
            ("const ACTIVE: bool = cfg!(any(test, r#kani));", 37),
            ("const LABEL: &str = stringify!(\"é\", (kani), kani);", 38),
            ("const VALUE: u64 = kani::any();", 20),
        ] {
            std::fs::write(&path, format!("{}\n{extra}\n", source.trim_end()))?;
            let Err(error) = CapturedCoreProofs::read(&fixture.root) else {
                return Err(io::Error::other(
                    "The production core accepted a Kani reference",
                ));
            };
            assert_eq!(
                error.to_string(),
                format!(
                    "{relative}:{line}:{column}: unsupported use of `kani` in the production core"
                ),
                "{extra}"
            );
        }
        Ok(())
    })
}

#[test]
fn the_production_core_keeps_its_layout_and_decisions_under_kani() -> io::Result<()> {
    using_fixture(|fixture| {
        let path = fixture.root.join("crates/core/src/settings_lifetimes.rs");
        let source = std::fs::read_to_string(&path)?;
        let capacity = "pub const CAPACITY: usize = 65;";
        for replacement in [
            "pub const CAPACITY: usize = if cfg!(kani) { 2 } else { 65 };",
            "#[cfg(not(kani))] pub const CAPACITY: usize = 65; #[cfg(kani)] pub const CAPACITY: usize = 2;",
            "pub const CAPACITY: usize = 65; #[cfg(kani)] const LIMIT: usize = 2;",
            "pub const CAPACITY: usize = 65; fn select() { assert!(!cfg!(r#kani)); }",
        ] {
            let changed = source.replace(capacity, replacement);
            assert_ne!(changed, source);
            std::fs::write(&path, changed)?;
            assert!(
                matches!(CapturedCoreProofs::read(&fixture.root), Err(ProofError::ProductionKani { .. })),
                "{replacement}"
            );
        }
        Ok(())
    })
}

#[test]
fn a_pure_settings_constructor_can_serve_unit_tests_and_kani() -> io::Result<()> {
    using_fixture(|fixture| {
        let path = fixture.root.join("crates/core/src/settings_lifetimes.rs");
        let source = std::fs::read_to_string(&path)?;
        let method = "pub(crate) const fn shared_probe() -> usize { Self::CAPACITY }";
        for cfg in ["any(test, kani)", "any(test, not(kani))"] {
            std::fs::write(
                &path,
                format!("{source}\nimpl SettingsLifetimes {{ #[cfg({cfg})] {method} }}\n"),
            )?;
            let result = CapturedCoreProofs::read(&fixture.root);
            if cfg == "any(test, kani)" {
                result.map_err(io::Error::other)?;
            } else {
                assert!(matches!(result, Err(ProofError::ProductionKani { .. })));
            }
        }
        Ok(())
    })
}

#[test]
fn proof_plans_do_not_create_native_state_or_contact_the_daemon() -> io::Result<()> {
    using_fixture(|fixture| {
        let capture = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        let plan = super::plan(IMAGE).map_err(io::Error::other)?;
        assert!(ProofSuite::ALL.into_iter().all(|suite| plan
            .step(suite)
            .arguments
            .iter()
            .any(|argument| argument == IMAGE)));
        assert!(fixture.temporary.is_none());
        assert_eq!(
            capture
                .inputs()
                .filter(|(path, _)| path.starts_with("crates/core"))
                .count(),
            capture.inputs().count()
        );
        Ok(())
    })
}

#[test]
fn proof_outcomes_bind_the_actual_source_image_and_all_harnesses_after_native_json_deletion(
) -> io::Result<()> {
    for fault in [Fault::None, Fault::FullResult] {
        using_fixture(|fixture| {
            fixture.fault = fault;
            let capture = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
            let expected = SourceInputs::new(capture.inputs())
                .map_err(io::Error::other)?
                .key();
            std::fs::write(
                fixture.root.join("crates/core/src/lib.rs"),
                b"concurrent live edit",
            )?;
            let checked = verify_with(capture, IMAGE, |command, budget, mode| {
                fixture.perform(command, budget, mode)
            });
            let outcome = finish(checked, Ok(())).map_err(io::Error::other)?;
            assert_eq!(outcome.image(), IMAGE);
            assert_eq!(outcome.harnesses(), HARNESSES);
            assert_eq!(
                SourceInputs::new(outcome.inputs())
                    .map_err(io::Error::other)?
                    .key(),
                expected
            );
            assert_eq!(fixture.runs, 5);
            assert!(!fixture.working()?.exists());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn later_suite_failures_never_complete_an_earlier_suite() -> io::Result<()> {
    for completed in 1..ProofSuite::ALL.len() {
        for fault in [
            Fault::Missing,
            Fault::WrongTool,
            Fault::Uncovered,
            Fault::Oversized,
            Fault::ChangedSource,
            Fault::Interrupted,
            Fault::TimedOut,
        ] {
            using_fixture(|fixture| {
                let capture = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
                let checked = verify_with(capture, IMAGE, |command, budget, mode| {
                    if fixture.runs == completed {
                        fixture.fault = fault;
                    }
                    fixture.perform(command, budget, mode)
                });
                assert!(finish(checked, Ok(())).is_err());
                assert_eq!(fixture.runs, completed + 1);
                assert_eq!(
                    fixture.cleanups,
                    usize::from(matches!(fault, Fault::Interrupted | Fault::TimedOut))
                );
                assert!(!fixture.working()?.exists());
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[test]
fn successful_commands_require_a_bounded_regular_complete_current_native_result() -> io::Result<()>
{
    for fault in [
        Fault::Missing,
        Fault::Invalid,
        Fault::WrongTool,
        Fault::MissingHarness,
        Fault::Uncovered,
        Fault::Oversized,
    ] {
        using_fixture(|fixture| {
            fixture.fault = fault;
            let capture = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
            let checked = verify_with(capture, IMAGE, |command, budget, mode| {
                fixture.perform(command, budget, mode)
            });
            let Err(error) = finish(checked, Ok(())) else {
                return Err(io::Error::other("accepted an invalid native result"));
            };
            assert_eq!(fixture.runs, 1);
            if fault == Fault::Oversized {
                let limit = super::RESULTS_BYTE_LIMIT;
                assert!(error.to_string().contains(&format!("{} bytes", limit + 1)));
                assert!(error.to_string().contains(&format!("{limit} bytes")));
            }
            assert!(!fixture.working()?.exists());
            Ok(())
        })?;
    }
    Ok(())
}

fn reject_earlier_report(before: &str, after: &str) -> io::Result<()> {
    reject_report_in("proofs::connection_claims_are_exclusive", before, after)
}

fn reject_report_in(harness: &str, before: &str, after: &str) -> io::Result<()> {
    using_fixture(|fixture| {
        let path = fixture.root.join("crates/core/src/proofs.rs");
        let source = std::fs::read_to_string(&path)?;
        let changed = source.replacen(before, after, 1);
        assert_ne!(changed, source);
        std::fs::write(&path, changed)?;
        let capture = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        let checked = verify_with(capture, IMAGE, |command, budget, mode| {
            fixture.perform(command, budget, mode)
        });
        let message = checked
            .err()
            .ok_or_else(|| io::Error::other("A stale Kani report passed"))?
            .to_string();
        assert!(message.contains(harness), "{message}");
        let (prefix, _) = source
            .split_once(before)
            .ok_or_else(|| io::Error::other("missing original expression"))?;
        let line = prefix.lines().count();
        assert!(
            message.contains(&format!("line {line}, column 5")),
            "{message}"
        );
        assert_eq!(fixture.runs, 1);
        assert!(!fixture.working()?.exists());
        Ok(())
    })
}

#[test]
fn a_changed_goal_cannot_reuse_a_report_with_the_same_locations() -> io::Result<()> {
    reject_earlier_report("kani::cover!(!answered);", "kani::cover!(generation == 0);")
}

#[test]
fn exchanging_the_positions_of_two_cover_goals_invalidates_the_report() -> io::Result<()> {
    reject_earlier_report(
        "kani::cover!(answered);\n    kani::cover!(!answered);",
        "kani::cover!(!answered);\n    kani::cover!(answered);",
    )
}

#[test]
fn a_changed_assertion_cannot_reuse_a_report_with_the_same_goals() -> io::Result<()> {
    reject_earlier_report(
        "assert!(claimed.claim_connection() == Err(CoreError::ConnectionClaimed));",
        "assert!(claimed.claim_connection().is_err());",
    )
}

#[test]
fn a_report_missing_the_second_direct_assertion_is_incomplete() -> io::Result<()> {
    reject_earlier_report(
        "assert_eq!(ended.connection_claim(), ConnectionClaim::Released);",
        "assert!(ended.connection_claim() == ConnectionClaim::Released);",
    )
}

#[test]
fn an_obsolete_bridge_assertion_cannot_survive_in_the_report() -> io::Result<()> {
    reject_report_in(
        "proofs::bridge_membership_is_exclusive",
        "assert!(joined.leave(other) == Err(CoreError::WrongBridge));",
        "assert_eq!(joined.leave(other), Err(CoreError::WrongBridge));",
    )
}

#[test]
fn captured_proof_input_changes_prevent_completion_even_with_a_valid_native_report(
) -> io::Result<()> {
    using_fixture(|fixture| {
        fixture.fault = Fault::ChangedSource;
        let capture = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        let checked = verify_with(capture, IMAGE, |command, budget, mode| {
            fixture.perform(command, budget, mode)
        });
        assert!(finish(checked, Ok(())).is_err());
        assert!(!fixture.working()?.exists());
        Ok(())
    })
}

#[test]
fn interrupted_proofs_keep_container_and_supervisor_cleanup_failures() -> io::Result<()> {
    for fault in [Fault::Interrupted, Fault::TimedOut] {
        using_fixture(|fixture| {
            fixture.fault = fault;
            let capture = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
            let checked = verify_with(capture, IMAGE, |command, budget, mode| match mode {
                CommandMode::Work => fixture.perform(command, budget, mode),
                CommandMode::Cleanup => {
                    fixture.cleanups += 1;
                    Err(ProcessError::InvalidOutput)
                }
            });
            let error = finish(checked, Err(ProcessError::Interrupted))
                .err()
                .ok_or_else(|| io::Error::other("interrupted proof completed"))?
                .to_string();
            assert!(error.contains("proof cleanup failed"), "{error}");
            assert!(
                error.contains(if fault == Fault::TimedOut {
                    "deadline exceeded"
                } else {
                    "interrupted"
                }),
                "{error}"
            );
            assert_eq!(fixture.cleanups, 1);
            assert!(!fixture.working()?.exists());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn supervisor_failure_after_native_success_still_prevents_an_outcome() -> io::Result<()> {
    using_fixture(|fixture| {
        let capture = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        let checked = verify_with(capture, IMAGE, |command, budget, mode| {
            fixture.perform(command, budget, mode)
        });
        assert!(matches!(
            finish(checked, Err(ProcessError::InvalidOutput)),
            Err(ProofError::Process(ProcessError::InvalidOutput))
        ));
        assert!(!fixture.working()?.exists());
        Ok(())
    })
}

#[test]
fn proof_capture_preserves_exact_rust_file_and_individual_size_limits() -> io::Result<()> {
    using_fixture(|fixture| {
        let captured = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        let initial = captured
            .inputs()
            .filter(|(path, _)| path.extension().is_some_and(|extension| extension == "rs"))
            .count();
        for index in initial..64 {
            std::fs::write(
                fixture
                    .root
                    .join(format!("crates/core/src/padding_{index}.rs")),
                b" ",
            )?;
        }
        assert_eq!(
            CapturedCoreProofs::read(&fixture.root)
                .map_err(io::Error::other)?
                .inputs()
                .count(),
            66
        );
        std::fs::write(fixture.root.join("crates/core/src/excess.rs"), b" ")?;
        assert!(CapturedCoreProofs::read(&fixture.root).is_err());
        Ok(())
    })?;
    using_fixture(|fixture| {
        let path = fixture.root.join("crates/core/src/padding.rs");
        let bytes = vec![b' '; 1024 * 1024];
        std::fs::write(&path, &bytes)?;
        CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)?
            .set_len(1024 * 1024 + 1)?;
        assert!(CapturedCoreProofs::read(&fixture.root).is_err());
        Ok(())
    })?;
    using_fixture(|fixture| {
        let path = fixture.root.join("crates/core/proofs/Cargo.lock");
        let mut bytes = std::fs::read(&path)?;
        bytes.resize(16_384, b' ');
        std::fs::write(&path, bytes)?;
        CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)?
            .set_len(16_385)?;
        assert!(CapturedCoreProofs::read(&fixture.root).is_err());
        Ok(())
    })
}

#[test]
fn proof_capture_preserves_exact_total_size_and_depth_limits() -> io::Result<()> {
    using_fixture(|fixture| {
        let captured = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        let total: usize = captured.inputs().map(|(_, bytes)| bytes.len()).sum();
        let mut remaining = 8 * 1024 * 1024 - total;
        let mut index = 0;
        while remaining > 0 {
            let size = remaining.min(1024 * 1024);
            std::fs::write(
                fixture
                    .root
                    .join(format!("crates/core/src/padding_{index}.rs")),
                vec![b' '; size],
            )?;
            remaining -= size;
            index += 1;
        }
        let captured = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        assert_eq!(
            captured
                .inputs()
                .map(|(_, bytes)| bytes.len())
                .sum::<usize>(),
            8 * 1024 * 1024
        );
        std::fs::write(fixture.root.join("crates/core/src/excess.rs"), b" ")?;
        assert!(CapturedCoreProofs::read(&fixture.root).is_err());
        Ok(())
    })?;
    using_fixture(|fixture| {
        let mut directory = fixture.root.join("crates/core/src");
        for _ in 0..8 {
            directory.push("nested");
            std::fs::create_dir(&directory)?;
        }
        std::fs::write(directory.join("fixture.rs"), b" ")?;
        CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
        directory.push("excess");
        std::fs::create_dir(&directory)?;
        assert!(CapturedCoreProofs::read(&fixture.root).is_err());
        Ok(())
    })
}

#[test]
fn proof_working_directory_reservations_preserve_existing_entries_and_bound_attempts(
) -> io::Result<()> {
    using_fixture(|fixture| {
        let parent = fixture.root.join("reservations");
        std::fs::create_dir(&parent)?;
        let foreign = parent.join("rusterisk-core-proofs-fixture");
        std::fs::create_dir(&foreign)?;
        std::fs::write(foreign.join("foreign"), b"keep")?;
        let (identity, directory) = super::reserve(&parent, "fixture").map_err(io::Error::other)?;
        assert_eq!(identity, "fixture-1");
        assert_ne!(directory, foreign);
        for index in 2..32 {
            std::fs::create_dir(parent.join(format!("rusterisk-core-proofs-fixture-{index}")))?;
        }
        assert!(
            matches!(super::reserve(&parent,"fixture"),Err(ProofError::Io(error)) if error.kind()==io::ErrorKind::AlreadyExists)
        );
        assert_eq!(std::fs::read(foreign.join("foreign"))?, b"keep");
        assert_eq!(
            std::fs::read_dir(parent)?
                .collect::<io::Result<Vec<_>>>()?
                .len(),
            32
        );
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn symlinked_native_output_and_failed_directory_cleanup_prevent_completion() -> io::Result<()> {
    for fault in [Fault::LinkedResult, Fault::BlockedCleanup] {
        using_fixture(|fixture| {
            fixture.fault = fault;
            let capture = CapturedCoreProofs::read(&fixture.root).map_err(io::Error::other)?;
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

#[cfg(unix)]
#[test]
fn proof_capture_rejects_redirected_source_roots() -> io::Result<()> {
    using_fixture(|fixture| {
        let source = fixture.root.join("crates/core/src");
        let moved = fixture.root.join("outside");
        std::fs::rename(&source, &moved)?;
        std::os::unix::fs::symlink(&moved, &source)?;
        assert!(CapturedCoreProofs::read(&fixture.root).is_err());
        Ok(())
    })
}
