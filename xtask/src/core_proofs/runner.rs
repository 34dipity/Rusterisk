use super::{
    CapturedCoreProofs, CoreProofPlan, ProofError, ProofSuite, HARNESSES, RESULTS_BYTE_LIMIT,
};
use crate::process::{
    docker_command, remove_container, run_as_owner, CommandSupervisor, ProcessError, REMOVAL_PAUSE,
};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy)]
pub enum Execution {
    DryRun,
    Run,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandMode {
    Work,
    Cleanup,
}

/// Completed proof outcomes require the actual supervised execution path.
///
/// ```compile_fail
/// use xtask::core_proofs::{CoreProofOutcome, ProofError, Execution, execute};
/// fn synthetic(image: &str) -> Result<CoreProofOutcome, ProofError> {
///     execute(Execution::DryRun, image)
/// }
/// ```
pub struct CoreProofOutcome {
    captured: CapturedCoreProofs,
    plan: CoreProofPlan,
}

impl CoreProofOutcome {
    pub fn inputs(&self) -> impl ExactSizeIterator<Item = (&Path, &[u8])> {
        self.captured.inputs()
    }
    pub fn image(&self) -> &str {
        self.plan.image()
    }
    pub const fn harnesses(&self) -> &[&'static str] {
        &HARNESSES
    }
}

pub fn plan(image: &str) -> Result<CoreProofPlan, ProofError> {
    let directory = std::env::temp_dir().join("rusterisk-core-proofs-preview");
    CoreProofPlan::new(
        "preview",
        directory
            .join("source/crates/core")
            .to_str()
            .ok_or(ProofError::Plan)?,
        directory.join("results").to_str().ok_or(ProofError::Plan)?,
        image,
    )
}

impl CapturedCoreProofs {
    pub fn verify(self, image: &str) -> Result<CoreProofOutcome, ProofError> {
        let preview = plan(image)?;
        let mut supervisor = CommandSupervisor::new().map_err(ProofError::Process)?;
        let operation = verify_with(self, preview.image(), |command, budget, mode| match mode {
            CommandMode::Work => supervisor.run(command, budget),
            CommandMode::Cleanup => supervisor.run_cleanup(command, budget),
        });
        finish(operation, supervisor.finish())
    }
}

struct CheckedProof {
    captured: CapturedCoreProofs,
    plan: CoreProofPlan,
}

fn combine<T>(
    operation: Result<T, ProofError>,
    cleanup: Result<(), ProcessError>,
) -> Result<T, ProofError> {
    match (operation, cleanup) {
        (operation, Ok(())) => operation,
        (Ok(_), Err(error)) => Err(ProofError::Process(error)),
        (Err(operation), Err(cleanup)) => Err(ProofError::Cleanup {
            operation: operation.to_string(),
            cleanup,
        }),
    }
}

fn finish(
    operation: Result<CheckedProof, ProofError>,
    cleanup: Result<(), ProcessError>,
) -> Result<CoreProofOutcome, ProofError> {
    combine(operation, cleanup).map(|checked| CoreProofOutcome {
        captured: checked.captured,
        plan: checked.plan,
    })
}

fn reserve(parent: &Path, identity: &str) -> Result<(String, PathBuf), ProofError> {
    for attempt in 0..32 {
        let identity = if attempt == 0 {
            identity.to_owned()
        } else {
            format!("{identity}-{attempt}")
        };
        let directory = parent.join(format!("rusterisk-core-proofs-{identity}"));
        match std::fs::create_dir(&directory) {
            Ok(()) => return Ok((identity, directory)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(ProofError::Io(error)),
        }
    }
    Err(ProofError::Io(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "proof directory reservation limit exceeded",
    )))
}

fn print(plan: &CoreProofPlan) {
    let steps = ProofSuite::ALL.map(|suite| plan.step(suite));
    println!(
        "Kani 0.68.0: {} harnesses; snapshot the production core; temporary source <= 8 MiB; native export <= 128 MiB; each accepted report <= {} MiB; total budget={}s, limited by remaining whole seconds",
        HARNESSES.len(),
        RESULTS_BYTE_LIMIT / (1024 * 1024),
        CoreProofPlan::TOTAL.as_secs()
    );
    for step in steps {
        println!(
            "maximum budget={}s docker {}",
            step.budget.as_secs(),
            step.arguments.join(" ")
        );
    }
    let cleanup = plan.cleanup();
    println!(
        "interruption cleanup: budget={}s docker {}",
        cleanup.budget.as_secs(),
        cleanup.arguments.join(" ")
    );
}

fn native_bytes(
    captured: &CapturedCoreProofs,
    results: &Path,
    suite: ProofSuite,
) -> Result<Vec<u8>, ProofError> {
    let directory = results.join(suite.directory());
    if !std::fs::symlink_metadata(&directory)?.is_dir() {
        return Err(ProofError::Results);
    }
    let path = directory.join("kani.json");
    let metadata = std::fs::symlink_metadata(&path)?;
    if !metadata.is_file() {
        return Err(ProofError::Results);
    }
    super::validate_size(metadata.len())?;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(RESULTS_BYTE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    let results = super::validate_selected(&bytes, suite.harnesses())?;
    super::conditions::validate(&captured.contracts, &results)?;
    Ok(bytes)
}

fn native(captured: &CapturedCoreProofs, results: &Path) -> Result<(), ProofError> {
    for suite in ProofSuite::ALL {
        native_bytes(captured, results, suite)?;
    }
    Ok(())
}

fn perform_plan(
    plan: &CoreProofPlan,
    captured: &CapturedCoreProofs,
    source: &Path,
    perform: &mut impl FnMut(&mut Command, Duration, CommandMode) -> Result<(), ProcessError>,
) -> Result<(), ProofError> {
    let results = Path::new(&plan.results);
    let started = Instant::now();
    for suite in ProofSuite::ALL {
        std::fs::create_dir(results.join(suite.directory()))?;
        follow(
            perform_suite(plan, suite, started.elapsed(), perform),
            captured.check(source),
            "captured proof source check failed",
        )?;
        native_bytes(captured, results, suite)?;
    }
    Ok(())
}

fn perform_suite(
    plan: &CoreProofPlan,
    suite: ProofSuite,
    elapsed: Duration,
    perform: &mut impl FnMut(&mut Command, Duration, CommandMode) -> Result<(), ProcessError>,
) -> Result<(), ProofError> {
    let step = plan.step_after(suite, elapsed)?;
    println!("{} budget={}s", suite.directory(), step.budget.as_secs());
    let result = perform(
        &mut run_as_owner(&step.arguments, Path::new(&plan.results))?,
        step.budget,
        CommandMode::Work,
    );
    let cleanup = match &result {
        Ok(()) | Err(ProcessError::Status(_)) => Ok(()),
        Err(
            ProcessError::Io(_)
            | ProcessError::Timeout
            | ProcessError::InvalidBudget
            | ProcessError::InvalidOutput
            | ProcessError::Interrupted
            | ProcessError::UnsupportedSupervision
            | ProcessError::Cleanup { .. },
        ) => {
            let cleanup = plan.cleanup();
            remove_container(
                &cleanup.arguments,
                Path::new(&plan.results),
                |arguments, output| {
                    perform(
                        &mut docker_command(arguments, output),
                        cleanup.budget,
                        CommandMode::Cleanup,
                    )
                },
                || std::thread::sleep(REMOVAL_PAUSE),
            )
        }
    };
    combine(result.map_err(ProofError::Process), cleanup)
}

fn follow<T>(
    operation: Result<T, ProofError>,
    follow_up: Result<(), ProofError>,
    context: &'static str,
) -> Result<T, ProofError> {
    match (operation, follow_up) {
        (operation, Ok(())) => operation,
        (Ok(_), Err(error)) => Err(error),
        (Err(operation), Err(error)) => Err(ProofError::FollowUp {
            operation: operation.to_string(),
            context,
            follow_up: error.to_string(),
        }),
    }
}

#[cfg(unix)]
pub(crate) struct RetainedProof {
    checked: CheckedProof,
    source: PathBuf,
    results: PathBuf,
}

#[cfg(unix)]
impl RetainedProof {
    pub(crate) fn source_root(&self) -> &Path {
        Path::new(&self.checked.plan.source)
    }

    pub(crate) fn results_root(&self) -> &Path {
        &self.results
    }

    pub(crate) fn check(&self) -> Result<(), ProofError> {
        follow(
            self.checked.captured.check(&self.source),
            native(&self.checked.captured, &self.results),
            "retained proof output check failed",
        )
    }

    pub(crate) fn preserve(&self, directory: &Path) -> Result<(), ProofError> {
        use std::io::Write;
        self.checked
            .captured
            .write(&directory.join("core-source"))?;
        let results = directory.join("results");
        std::fs::create_dir(&results)?;
        for suite in ProofSuite::ALL {
            let bytes = native_bytes(&self.checked.captured, &self.results, suite)?;
            let directory = results.join(suite.directory());
            std::fs::create_dir(&directory)?;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(directory.join("kani.json"))?;
            file.write_all(&bytes)?;
            file.flush()?;
        }
        Ok(())
    }

    pub(crate) fn into_outcome(self) -> CoreProofOutcome {
        CoreProofOutcome {
            captured: self.checked.captured,
            plan: self.checked.plan,
        }
    }

    pub(crate) fn check_preserved(&self, directory: &Path) -> Result<(), ProofError> {
        follow(
            self.checked.captured.check(&directory.join("core-source")),
            native(&self.checked.captured, &directory.join("results")),
            "preserved proof output check failed",
        )
    }
}

#[cfg(unix)]
pub(crate) fn verify_retained(
    captured: CapturedCoreProofs,
    image: &str,
    identity: &str,
    directory: &Path,
    mut perform: impl FnMut(&mut Command, Duration, CommandMode) -> Result<(), ProcessError>,
) -> Result<RetainedProof, ProofError> {
    let source = directory.join("source");
    let results = directory.join("results");
    let plan = CoreProofPlan::new(
        identity,
        source
            .join("crates/core")
            .to_str()
            .ok_or(ProofError::Plan)?,
        results.to_str().ok_or(ProofError::Plan)?,
        image,
    )?;
    captured.write(&source)?;
    std::fs::create_dir(&results)?;
    print(&plan);
    perform_plan(&plan, &captured, &source, &mut perform)?;
    Ok(RetainedProof {
        checked: CheckedProof { captured, plan },
        source,
        results,
    })
}

#[cfg(unix)]
pub(crate) fn read_retained(
    captured: CapturedCoreProofs,
    source: &Path,
    results: &Path,
    plan: CoreProofPlan,
) -> Result<CoreProofOutcome, ProofError> {
    follow(
        captured.check(source),
        native(&captured, results),
        "retained proof output check failed",
    )?;
    Ok(CoreProofOutcome { captured, plan })
}

fn verify_with(
    captured: CapturedCoreProofs,
    image: &str,
    mut perform: impl FnMut(&mut Command, Duration, CommandMode) -> Result<(), ProcessError>,
) -> Result<CheckedProof, ProofError> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ProofError::Plan)?
        .as_nanos();
    let (identity, directory) = reserve(
        &std::env::temp_dir(),
        &format!("{}-{stamp}", std::process::id()),
    )?;
    let source = directory.join("source");
    let results = directory.join("results");
    let operation = (|| {
        captured.write(&source)?;
        std::fs::create_dir(&results)?;
        let plan = CoreProofPlan::new(
            &identity,
            source
                .join("crates/core")
                .to_str()
                .ok_or(ProofError::Plan)?,
            results.to_str().ok_or(ProofError::Plan)?,
            image,
        )?;
        print(&plan);
        perform_plan(&plan, &captured, &source, &mut perform)?;
        Ok(plan)
    })();
    combine(
        operation,
        std::fs::remove_dir_all(directory).map_err(ProcessError::Io),
    )
    .map(|plan| CheckedProof { captured, plan })
}

pub fn execute(execution: Execution, image: &str) -> Result<(), ProofError> {
    let captured = CapturedCoreProofs::read(&std::env::current_dir()?)?;
    match execution {
        Execution::DryRun => {
            print(&plan(image)?);
            Ok(())
        }
        Execution::Run => {
            let outcome = captured.verify(image)?;
            println!(
                "core proofs: {} Kani harnesses passed with reachable contracts",
                outcome.harnesses().len()
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, unix))]
pub(crate) use tests::fixture as artifact_fixture;
