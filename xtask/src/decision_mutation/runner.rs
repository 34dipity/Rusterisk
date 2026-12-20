use super::{Campaign, DecisionMutationError, Inventory, Phase, Plan, Scope, SCOPE};
use crate::{
    core_assurance::Execution,
    process::{CommandSupervisor, ProcessError},
    release_check::CapturedReleaseSource,
};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_REPORT_BYTES: u64 = 8 * 1024 * 1024;
/// The exit status of cargo-mutants after a change that no test noticed.
const CHANGE_MISSED: i32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommandMode {
    Work,
    Cleanup,
}

fn source_error(error: impl std::fmt::Display) -> DecisionMutationError {
    DecisionMutationError::Source(error.to_string())
}

fn follow<T>(
    operation: Result<T, DecisionMutationError>,
    cleanup: Result<(), DecisionMutationError>,
    context: &'static str,
) -> Result<T, DecisionMutationError> {
    match (operation, cleanup) {
        (operation, Ok(())) => operation,
        (Ok(_), Err(error)) => Err(error),
        (Err(operation), Err(follow_up)) => Err(DecisionMutationError::FollowUp {
            operation: operation.to_string(),
            context,
            follow_up: follow_up.to_string(),
        }),
    }
}

fn reserve(parent: &Path, identity: &str) -> Result<(String, PathBuf), DecisionMutationError> {
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut private = builder;
        private.mode(0o700);
        private
    };
    for attempt in 0..32 {
        let identity = if attempt == 0 {
            identity.to_owned()
        } else {
            format!("{identity}-{attempt}")
        };
        let directory = parent.join(format!("rusterisk-decision-mutation-{identity}"));
        match builder.create(&directory) {
            Ok(()) => return Ok((identity, directory)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "decision mutation directory reservation limit exceeded",
    )
    .into())
}

fn read(path: &Path) -> Result<Vec<u8>, DecisionMutationError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(DecisionMutationError::Results(format!(
                "{}: the container left no report",
                path.display()
            )));
        }
        Err(error) => return Err(error.into()),
    };
    // A link in the path could lead out of the campaign directory.
    if !metadata.is_file() || metadata.len() > MAX_REPORT_BYTES || fs::canonicalize(path)? != path {
        return Err(DecisionMutationError::Results(format!(
            "{}: not a bounded regular report",
            path.display()
        )));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_REPORT_BYTES)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn plan_in(identity: &str, directory: &Path, image: &str) -> Result<Plan, DecisionMutationError> {
    let path = |name: &str| {
        directory
            .join(name)
            .to_str()
            .map(str::to_owned)
            .ok_or(DecisionMutationError::Plan)
    };
    Plan::new(identity, &path("source")?, &path("state")?, image)
}

/// Names the file in the state directory that holds the evidence of a phase.
fn report(phase: Phase) -> Option<PathBuf> {
    let label = phase.label();
    match phase {
        Phase::Fetch => None,
        Phase::List(_) => Some(format!("{label}.txt").into()),
        Phase::Part(..) => Some(Path::new(&label).join("mutants.out/outcomes.json")),
    }
}

fn print(scope: &Scope, plan: &Plan) {
    for group in scope.groups {
        println!(
            "decision mutation: {}: {} files; {} parts",
            group.label,
            group.files.len(),
            group.shards
        );
    }
    for phase in Phase::all(scope) {
        let step = plan.step(phase);
        println!(
            "phase={} budget={}s docker {}",
            phase.label(),
            step.budget.as_secs(),
            step.arguments.join(" ")
        );
        let cleanup = plan.cleanup(phase);
        println!(
            "interruption cleanup: budget={}s docker {}",
            cleanup.budget.as_secs(),
            cleanup.arguments.join(" ")
        );
    }
}

fn run_phase(
    plan: &Plan,
    phase: Phase,
    state: &Path,
    perform: &mut impl FnMut(&mut Command, Duration, CommandMode) -> Result<(), ProcessError>,
) -> Result<(), DecisionMutationError> {
    let label = phase.label();
    let create = |suffix: &str| {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(state.join(format!("{label}{suffix}")))
    };
    let step = plan.step(phase);
    let mut command = Command::new("docker");
    command.args(step.arguments.iter().take(1));
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Without capabilities, Linux also keeps root out of a directory of another user.
        let owner = fs::metadata(state)?;
        command.arg(format!("--user={}:{}", owner.uid(), owner.gid()));
    }
    command
        .args(step.arguments.iter().skip(1))
        .stdout(create(".txt")?)
        .stderr(create(".stderr.txt")?);
    let started = Instant::now();
    let result = perform(&mut command, step.budget, CommandMode::Work);
    println!(
        "phase={label} elapsed={:.1}s",
        started.elapsed().as_secs_f64()
    );
    match result {
        Ok(()) => Ok(()),
        Err(ProcessError::Status(status))
            if matches!(phase, Phase::Part(..)) && status.code() == Some(CHANGE_MISSED) =>
        {
            Ok(())
        }
        Err(source @ ProcessError::Status(_)) => {
            Err(DecisionMutationError::Phase { label, source })
        }
        Err(source) => {
            let cleanup = plan.cleanup(phase);
            follow(
                Err(DecisionMutationError::Phase { label, source }),
                perform(
                    Command::new("docker").args(cleanup.arguments),
                    cleanup.budget,
                    CommandMode::Cleanup,
                )
                .map_err(DecisionMutationError::Process),
                "decision mutation container cleanup failed",
            )
        }
    }
}

fn run(
    scope: &Scope,
    captured: &CapturedReleaseSource,
    plan: &Plan,
    directory: &Path,
    perform: &mut impl FnMut(&mut Command, Duration, CommandMode) -> Result<(), ProcessError>,
) -> Result<usize, DecisionMutationError> {
    let source = directory.join("source");
    let state = directory.join("state");
    captured
        .write(&source, &directory.join("browser"))
        .map_err(source_error)?;
    fs::create_dir_all(state.join("cargo"))?;
    let mut reports = BTreeMap::new();
    for phase in Phase::all(scope) {
        follow(
            run_phase(plan, phase, &state, perform),
            captured.check(&source).map_err(source_error),
            "decision mutation source check failed",
        )?;
        // The next container can write to the same directory.
        if let Some(path) = report(phase) {
            reports.insert(phase.label(), read(&state.join(path))?);
        }
    }
    let reported = |phase: Phase| {
        reports
            .get(&phase.label())
            .ok_or(DecisionMutationError::Plan)
    };
    let mut caught = 0;
    for group in scope.groups {
        let inventory = Inventory::read(group, reported(Phase::List(group))?)?;
        let mut campaign = Campaign::new(&inventory);
        for part in 0..group.shards {
            campaign.add(reported(Phase::Part(group, part))?)?;
        }
        let equivalent: Vec<_> = scope
            .equivalent
            .iter()
            .filter(|entry| group.files.contains(&entry.file))
            .copied()
            .collect();
        let noticed = campaign.finish(&equivalent)?;
        println!(
            "decision mutation: {}: {} changes; {noticed} noticed by a test; {} recorded as harmless",
            group.label,
            inventory.len(),
            equivalent.len()
        );
        caught += noticed;
    }
    Ok(caught)
}

fn verify_with(
    scope: &Scope,
    root: &Path,
    image: &str,
    mut perform: impl FnMut(&mut Command, Duration, CommandMode) -> Result<(), ProcessError>,
) -> Result<usize, DecisionMutationError> {
    let captured = CapturedReleaseSource::read(root).map_err(source_error)?;
    scope.check(captured.files().map(|(path, _)| path))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let (identity, directory) = reserve(
        &fs::canonicalize(std::env::temp_dir())?,
        &format!("{}-{stamp}", std::process::id()),
    )?;
    let operation = plan_in(&identity, &directory, image).and_then(|plan| {
        print(scope, &plan);
        run(scope, &captured, &plan, &directory, &mut perform)
    });
    follow(
        operation,
        fs::remove_dir_all(&directory).map_err(DecisionMutationError::Io),
        "decision mutation temporary cleanup failed",
    )
}

pub fn execute(execution: Execution, image: &str) -> Result<(), DecisionMutationError> {
    let root = std::env::current_dir()?;
    match execution {
        Execution::DryRun => {
            let captured = CapturedReleaseSource::read(&root).map_err(source_error)?;
            SCOPE.check(captured.files().map(|(path, _)| path))?;
            let directory = std::env::temp_dir().join("rusterisk-decision-mutation-preview");
            print(&SCOPE, &plan_in("preview", &directory, image)?);
            Ok(())
        }
        Execution::Run => {
            let mut supervisor =
                CommandSupervisor::new().map_err(DecisionMutationError::Process)?;
            let operation = verify_with(&SCOPE, &root, image, |command, budget, mode| match mode {
                CommandMode::Work => supervisor.run(command, budget),
                CommandMode::Cleanup => supervisor.run_cleanup(command, budget),
            });
            let caught = follow(
                operation,
                supervisor.finish().map_err(DecisionMutationError::Process),
                "decision mutation supervisor cleanup failed",
            )?;
            println!("decision mutation: complete; a test notices {caught} changes");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;
