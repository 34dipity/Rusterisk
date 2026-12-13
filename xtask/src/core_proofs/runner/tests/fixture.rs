use super::{CapturedCoreProofs, CommandMode};
use crate::{
    core_proofs::{ProofSuite, HARNESS_COVERS, RESULTS_BYTE_LIMIT},
    process::ProcessError,
};
use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
pub const IMAGE: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    None,
    FullResult,
    Missing,
    Invalid,
    WrongTool,
    MissingHarness,
    Uncovered,
    Oversized,
    ChangedSource,
    Interrupted,
    TimedOut,
    #[cfg(unix)]
    LinkedResult,
    #[cfg(unix)]
    BlockedCleanup,
}
pub struct Fixture {
    pub root: PathBuf,
    pub fault: Fault,
    pub temporary: Option<PathBuf>,
    pub runs: usize,
    pub cleanups: usize,
}

#[path = "export.rs"]
mod export;

fn native_result(suite: ProofSuite) -> io::Result<Vec<u8>> {
    let selected: Vec<_> = HARNESS_COVERS
        .iter()
        .copied()
        .filter(|(name, _)| suite.harnesses().contains(name))
        .collect();
    let project = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| io::Error::other("workspace missing"))?;
    let baseline = CapturedCoreProofs::read(project).map_err(io::Error::other)?;
    let mut report = export::report(&selected);
    for (index, (name, _)) in selected.iter().enumerate() {
        let contract = baseline
            .contracts
            .get(*name)
            .ok_or_else(|| io::Error::other("missing goals"))?;
        let counts = &mut report["property_details"][index]["property_details"];
        counts["passed"] = contract.assertions.len().into();
        counts["total_properties"] = (contract.assertions.len() + contract.covers.len()).into();
        let checks = report["verification_results"]["results"][index]["checks"]
            .as_array_mut()
            .ok_or_else(|| io::Error::other("missing checks"))?;
        for (check, goal) in checks.iter_mut().skip(1).zip(&contract.covers) {
            check["location"]["line"] = goal.line.to_string().into();
            check["location"]["column"] = goal.column.to_string().into();
            check["description"] = format!("cover condition: {}", goal.expression).into();
        }
        let template = checks[0].clone();
        checks.splice(
            ..1,
            contract.assertions.iter().map(|assertion| {
                let mut check = template.clone();
                check["location"]["line"] = assertion.line.to_string().into();
                check["location"]["column"] = assertion.column.to_string().into();
                check["description"] = format!("assertion failed: {}", assertion.expression).into();
                check
            }),
        );
        for (position, check) in checks.iter_mut().enumerate() {
            check["id"] = (position + 1).into();
        }
    }
    serde_json::to_vec(&report).map_err(io::Error::other)
}

#[test]
fn the_native_fixture_reports_both_bridge_assertions() -> io::Result<()> {
    let suite = ProofSuite::Ownership;
    let bytes = native_result(suite)?;
    let results = crate::core_proofs::validate_selected(&bytes, suite.harnesses())
        .map_err(io::Error::other)?;
    let bridge = results
        .iter()
        .find(|result| result.harness_id == "proofs::bridge_membership_is_exclusive")
        .ok_or_else(|| io::Error::other("missing bridge proof"))?;
    for reason in ["AlreadyBridged", "WrongBridge"] {
        assert!(
            bridge.checks.iter().any(|check| {
                check.category == "assertion"
                    && check
                        .description
                        .as_ref()
                        .is_some_and(|text| text.contains(reason))
            }),
            "{reason}"
        );
    }
    Ok(())
}

impl Fixture {
    pub fn working(&self) -> io::Result<&Path> {
        self.temporary
            .as_deref()
            .ok_or_else(|| io::Error::other("proof working directory missing"))
    }
    pub(in crate::core_proofs::runner) fn perform(
        &mut self,
        command: &mut Command,
        budget: Duration,
        mode: CommandMode,
    ) -> Result<(), ProcessError> {
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(command.get_program(), "docker");
        match mode {
            CommandMode::Cleanup => {
                self.cleanups += 1;
                assert_eq!(budget.as_secs(), 30);
                assert_eq!(&args[..3], ["rm", "--force", "--volumes"]);
                assert_eq!(args.len(), 4);
                assert!(args[3].starts_with("rusterisk-core-proofs-"));
                return Ok(());
            }
            CommandMode::Work => {}
        }
        assert_eq!(budget.as_secs(), 510);
        assert!(args.iter().any(|arg| arg == "490s"));
        let suite = ProofSuite::ALL
            .get(self.runs)
            .copied()
            .ok_or(ProcessError::InvalidOutput)?;
        let selected: Vec<_> = args
            .windows(2)
            .filter(|pair| pair[0] == "--harness")
            .map(|pair| pair[1].as_str())
            .collect();
        assert_eq!(selected, suite.harnesses());
        self.runs += 1;
        let results = args
            .iter()
            .find_map(|arg| {
                arg.strip_prefix("type=bind,source=")
                    .and_then(|path| path.strip_suffix(",target=/results"))
            })
            .map(PathBuf::from)
            .ok_or(ProcessError::InvalidOutput)?;
        assert!(results.ends_with(suite.directory()));
        self.temporary = results.ancestors().nth(2).map(Path::to_owned);
        let source = args
            .iter()
            .find_map(|arg| {
                arg.strip_prefix("type=bind,source=")
                    .and_then(|path| path.strip_suffix(",target=/project,readonly"))
            })
            .map(PathBuf::from)
            .ok_or(ProcessError::InvalidOutput)?;
        let bytes = native_result(suite)?;
        let text = String::from_utf8(bytes).map_err(io::Error::other)?;
        let result = results.join("kani.json");
        match self.fault {
            Fault::None | Fault::Interrupted | Fault::TimedOut => std::fs::write(&result, text)?,
            Fault::FullResult => {
                let mut bytes = text.into_bytes();
                bytes.resize(RESULTS_BYTE_LIMIT, b' ');
                std::fs::write(&result, bytes)?;
            }
            Fault::Missing => {}
            Fault::Invalid => std::fs::write(&result, b"{}")?,
            Fault::WrongTool => std::fs::write(&result, text.replace("6.11.0", "6.10.0"))?,
            Fault::MissingHarness => {
                let mut report: serde_json::Value =
                    serde_json::from_str(&text).map_err(io::Error::other)?;
                let cases = report
                    .pointer_mut("/verification_results/results")
                    .and_then(serde_json::Value::as_array_mut)
                    .ok_or(ProcessError::InvalidOutput)?;
                cases.pop().ok_or(ProcessError::InvalidOutput)?;
                std::fs::write(
                    &result,
                    serde_json::to_vec(&report).map_err(io::Error::other)?,
                )?;
            }
            Fault::Uncovered => std::fs::write(&result, text.replace("Satisfied", "Uncovered"))?,
            Fault::Oversized => {
                std::fs::File::create(&result)?.set_len(RESULTS_BYTE_LIMIT as u64 + 1)?;
            }
            Fault::ChangedSource => {
                std::fs::write(&result, text)?;
                std::fs::write(source.join("src/lib.rs"), b"changed captured source")?;
            }
            #[cfg(unix)]
            Fault::LinkedResult => {
                let outside = self.root.join("native.json");
                std::fs::write(&outside, text)?;
                std::os::unix::fs::symlink(outside, &result)?;
            }
            #[cfg(unix)]
            Fault::BlockedCleanup => {
                use std::os::unix::fs::PermissionsExt;
                std::fs::write(&result, text)?;
                std::fs::set_permissions(&results, std::fs::Permissions::from_mode(0o555))?;
            }
        }
        match self.fault {
            Fault::Interrupted => Err(ProcessError::Interrupted),
            Fault::TimedOut => Err(ProcessError::Timeout),
            Fault::None
            | Fault::FullResult
            | Fault::Missing
            | Fault::Invalid
            | Fault::WrongTool
            | Fault::MissingHarness
            | Fault::Uncovered
            | Fault::Oversized
            | Fault::ChangedSource => Ok(()),
            #[cfg(unix)]
            Fault::LinkedResult | Fault::BlockedCleanup => Ok(()),
        }
    }
    #[cfg(unix)]
    pub fn perform_work(
        &mut self,
        command: &mut Command,
        budget: Duration,
    ) -> Result<(), ProcessError> {
        self.perform(command, budget, CommandMode::Work)
    }

    #[cfg(unix)]
    pub fn perform_cleanup(
        &mut self,
        command: &mut Command,
        budget: Duration,
    ) -> Result<(), ProcessError> {
        self.perform(command, budget, CommandMode::Cleanup)
    }

    fn close(self) -> io::Result<()> {
        if let Some(path) = self.temporary {
            if path.exists() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    for suite in ProofSuite::ALL {
                        let results = path.join("results").join(suite.directory());
                        if results.exists() {
                            std::fs::set_permissions(
                                results,
                                std::fs::Permissions::from_mode(0o755),
                            )?;
                        }
                    }
                }
                std::fs::remove_dir_all(path)?;
            }
        }
        std::fs::remove_dir_all(self.root)
    }
}
#[track_caller]
pub fn using_fixture(test: impl FnOnce(&mut Fixture) -> io::Result<()>) -> io::Result<()> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let root = std::fs::canonicalize(std::env::temp_dir())?.join(format!(
        "rusterisk-proof-fixture-{}-{stamp}-{}",
        std::process::id(),
        std::panic::Location::caller().line()
    ));
    std::fs::create_dir(&root)?;
    let mut fixture = Fixture {
        root,
        fault: Fault::None,
        temporary: None,
        runs: 0,
        cleanups: 0,
    };
    let operation = (|| {
        let project = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or_else(|| io::Error::other("workspace missing"))?;
        CapturedCoreProofs::read(project)
            .map_err(io::Error::other)?
            .write(&fixture.root)
            .map_err(io::Error::other)?;
        test(&mut fixture)
    })();
    match (operation, fixture.close()) {
        (result, Ok(())) => result,
        (Ok(()), Err(error)) => Err(error),
        (Err(operation), Err(cleanup)) => Err(io::Error::other(format!(
            "{operation}; proof fixture cleanup failed: {cleanup}"
        ))),
    }
}
