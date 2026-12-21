use super::{
    snapshot::{read_bounded, Snapshot},
    validate_miri_discovery, validate_miri_execution, validate_mutation_inventory, AssuranceError,
    CoreAssurancePlan, Execution, FieldMutation, Phase,
};
use crate::process::{run, run_as_owner, settle_container_removal, ProcessError, REMOVAL_PAUSE};
use std::{path::Path, process::Command};

#[derive(Clone, Copy)]
pub enum Task {
    Miri,
    Mutation,
}

fn combine<T>(
    operation: Result<T, AssuranceError>,
    cleanup: Result<(), ProcessError>,
) -> Result<T, AssuranceError> {
    match (operation, cleanup) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), Ok(())) => Err(error),
        (Ok(_), Err(error)) => Err(AssuranceError::Process(error)),
        (Err(operation), Err(cleanup)) => Err(AssuranceError::Cleanup {
            operation: operation.to_string(),
            cleanup,
        }),
    }
}

/// Removes the container of an interrupted phase, and counts Docker's own removal as completed cleanup.
pub(super) fn remove_interrupted(
    step: &crate::reference::Step,
    mut perform: impl FnMut(&mut Command, std::time::Duration) -> Result<(), ProcessError>,
) -> Result<(), ProcessError> {
    settle_container_removal(
        &step.arguments,
        |arguments| perform(Command::new("docker").args(arguments), step.budget),
        || std::thread::sleep(REMOVAL_PAUSE),
    )
}

/// Runs the command of a phase, and removes the container of an interrupted run.
fn run_phase(
    plan: &CoreAssurancePlan,
    phase: Phase,
    command: &mut Command,
    mut perform: impl FnMut(&mut Command, std::time::Duration) -> Result<(), ProcessError>,
) -> Result<(), AssuranceError> {
    let started = std::time::Instant::now();
    let outcome = perform(command, plan.step(phase).budget);
    println!(
        "phase={} elapsed={:.3}s",
        phase.label(),
        started.elapsed().as_secs_f64()
    );
    let interrupted = matches!(&outcome, Err(ProcessError::Io(_) | ProcessError::Timeout));
    let cleanup = if interrupted {
        remove_interrupted(&plan.cleanup(phase), &mut perform)
    } else {
        Ok(())
    };
    combine(outcome.map_err(AssuranceError::Process), cleanup)
}

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> Result<(), AssuranceError> {
    std::fs::create_dir_all(path.parent().ok_or(AssuranceError::Plan)?)?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    std::io::Write::write_all(&mut output, bytes)?;
    Ok(())
}

pub fn execute(task: Task, execution: Execution, image: &str) -> Result<(), AssuranceError> {
    let core = std::env::current_dir()?.join("crates/core");
    let snapshot = Snapshot::read(&core)?;
    let identity = match execution {
        Execution::DryRun => "preview".to_owned(),
        Execution::Run => format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| AssuranceError::Plan)?
                .as_nanos()
        ),
    };
    let directory = std::env::temp_dir().join(format!("rusterisk-core-assurance-{identity}"));
    let source = directory.join("source");
    let state = directory.join("state");
    let plan = CoreAssurancePlan::new(
        &identity,
        source.to_str().ok_or(AssuranceError::Plan)?,
        state.to_str().ok_or(AssuranceError::Plan)?,
        image,
    )?;
    let phases: &[Phase] = match task {
        Task::Miri => &[Phase::MiriSetup, Phase::MiriInventory, Phase::MiriTests],
        Task::Mutation => &[Phase::MutationInventory, Phase::Mutations],
    };
    println!("core assurance: {} integration targets; {} tests; source snapshot <= 8 MiB; native reports <= 4 MiB", snapshot.targets.len(), snapshot.tests.len());
    for phase in phases {
        let step = plan.step(*phase);
        println!(
            "phase={} budget={}s docker {}",
            phase.label(),
            step.budget.as_secs(),
            step.arguments.join(" ")
        );
        let cleanup = plan.cleanup(*phase);
        println!(
            "interruption cleanup: budget={}s docker {}",
            cleanup.budget.as_secs(),
            cleanup.arguments.join(" ")
        );
    }
    if matches!(task, Task::Mutation) {
        super::field_runner::preview(&plan, &directory, &state)?;
    }
    if matches!(execution, Execution::DryRun) {
        return Ok(());
    }
    std::fs::create_dir(&directory)?;
    let operation = (|| {
        std::fs::create_dir(&source)?;
        for name in ["cargo", "tmp", "results"] {
            std::fs::create_dir_all(state.join(name))?;
        }
        for file in &snapshot.files {
            if file.path.starts_with("src") || file.path.starts_with("tests") {
                write_new(&source.join(&file.path), &file.bytes)?;
            } else if file.path == Path::new("assurance/Cargo.lock") {
                write_new(&source.join("Cargo.lock"), &file.bytes)?;
            }
        }
        write_new(&source.join("Cargo.toml"), snapshot.normalized.as_bytes())?;
        let mut miri = None;
        let mut mutations = None;
        for phase in phases {
            let step = plan.step(*phase);
            let output = state.join(format!("{}.txt", phase.label()));
            let capture = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            let mut command = run_as_owner(&step.arguments, &state)?;
            command.stdout(capture);
            let checked = run_phase(&plan, *phase, &mut command, run);
            let capture = read_bounded(&output, 4 * 1024 * 1024);
            if let Err(error) = checked {
                match capture {
                    Ok(bytes) => eprintln!("{}", String::from_utf8_lossy(&bytes)),
                    Err(read_error) => {
                        eprintln!("assurance output could not be read: {read_error}")
                    }
                }
                return Err(error);
            }
            let bytes = capture?;
            match phase {
                Phase::MiriSetup => println!("{}", String::from_utf8_lossy(&bytes)),
                Phase::MiriInventory => {
                    miri = Some(validate_miri_discovery(
                        &bytes,
                        &snapshot.tests,
                        snapshot.targets.len(),
                    )?)
                }
                Phase::MiriTests => validate_miri_execution(
                    &bytes,
                    miri.as_ref().ok_or(AssuranceError::Inventory)?,
                )?,
                Phase::MutationInventory => mutations = Some(validate_mutation_inventory(&bytes)?),
                Phase::Mutations => {
                    let bytes = read_bounded(
                        &state.join("results/mutants.out/outcomes.json"),
                        4 * 1024 * 1024,
                    )?;
                    super::field_runner::execute(&snapshot, &plan, &directory, &state)?;
                    let result = super::mutation::validate_mutation_campaign(
                        &bytes,
                        mutations.as_ref().ok_or(AssuranceError::Inventory)?,
                        &FieldMutation::ALL,
                    );
                    if result.is_err() {
                        let capture = read_bounded(&state.join("mutations.txt"), 4 * 1024 * 1024)?;
                        eprintln!("{}", String::from_utf8_lossy(&capture));
                    }
                    result?;
                }
                Phase::FieldBuild(_) | Phase::FieldTests(_) => return Err(AssuranceError::Plan),
            }
        }
        if Snapshot::read(&core)?.files != snapshot.files {
            return Err(AssuranceError::Plan);
        }
        match task {
            Task::Miri => println!(
                "core Miri: {} tests passed without skipped tests",
                snapshot.tests.len()
            ),
            Task::Mutation => println!("core mutation: complete native outcomes accepted"),
        }
        Ok(())
    })();
    combine(
        operation,
        std::fs::remove_dir_all(directory).map_err(ProcessError::Io),
    )
}

#[cfg(test)]
mod tests {
    /// An interrupted phase counts Docker's own removal of its container as completed cleanup, and keeps the refusal for a remaining container.
    #[cfg(unix)]
    #[test]
    fn an_interrupted_phase_meets_the_removal_that_docker_already_performs() {
        use crate::{process::ProcessError, reference::Step};
        use std::os::unix::process::ExitStatusExt;
        let refused = || ProcessError::Status(std::process::ExitStatus::from_raw(256));
        let step = Step {
            arguments: Vec::from(["rm", "--force", "box"].map(str::to_owned)),
            budget: std::time::Duration::from_secs(30),
        };
        for (removing, sequence, expected) in [
            (true, ["rm", "container", "rm"], Ok(())),
            (
                false,
                ["rm", "container", "container"],
                Err(refused().to_string()),
            ),
        ] {
            let mut commands = Vec::new();
            let outcome = super::remove_interrupted(&step, |command, budget| {
                let program = (command.get_program(), budget);
                assert_eq!(program, (std::ffi::OsStr::new("docker"), step.budget));
                let subcommand = command.get_args().next().and_then(|a| a.to_str());
                commands.push(subcommand.unwrap_or_default().to_owned());
                let accepted = match subcommand {
                    Some("container") => removing || commands.len() > 2,
                    _ => removing && commands.len() > 1,
                };
                accepted.then_some(()).ok_or_else(refused)
            });
            let outcome = outcome.map_err(|error| error.to_string());
            assert_eq!(
                (outcome, commands),
                (expected, sequence.map(str::to_owned).to_vec())
            );
        }
    }

    /// A Miri or mutation phase that Docker interrupts reports its own failure alone, and a remaining container adds the refusal.
    #[cfg(unix)]
    #[test]
    fn an_interrupted_phase_reports_its_failure_beside_a_remaining_container(
    ) -> Result<(), super::super::AssuranceError> {
        use super::super::{CoreAssurancePlan, Phase};
        use crate::process::ProcessError;
        use std::os::unix::process::ExitStatusExt;
        let image = "registry.example/core-assurance@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let plan = CoreAssurancePlan::new("fixture", "/core", "/state", image)?;
        let refused = || ProcessError::Status(std::process::ExitStatus::from_raw(256));
        let primary = ProcessError::Timeout.to_string();
        let phases = [
            Phase::MiriSetup,
            Phase::MiriInventory,
            Phase::MiriTests,
            Phase::MutationInventory,
            Phase::Mutations,
        ];
        for phase in phases {
            let (step, cleanup) = (plan.step(phase), plan.cleanup(phase));
            for (removing, expected) in [
                (true, primary.clone()),
                (
                    false,
                    format!("{primary}; assurance cleanup failed: {}", refused()),
                ),
            ] {
                let mut calls = Vec::new();
                let mut command = std::process::Command::new("docker");
                command.args(&step.arguments);
                let outcome = super::run_phase(&plan, phase, &mut command, |command, budget| {
                    let arguments = command.get_args();
                    let arguments =
                        arguments.map(|argument| argument.to_string_lossy().into_owned());
                    let arguments = arguments.collect::<Vec<_>>();
                    let container = arguments.first().is_some_and(|first| first == "container");
                    calls.push((arguments, budget));
                    let accepted = match calls.len() {
                        1 => return Err(ProcessError::Timeout),
                        count if container => removing || count > 3,
                        count => removing && count > 2,
                    };
                    accepted.then_some(()).ok_or_else(refused)
                });
                let outcome = outcome.map_err(|error| error.to_string());
                let started = calls.first().cloned();
                let removed = calls.get(1).cloned();
                assert_eq!(
                    (outcome, calls.len(), started, removed),
                    (
                        Err(expected),
                        4,
                        Some((step.arguments.clone(), step.budget)),
                        Some((cleanup.arguments.clone(), cleanup.budget))
                    )
                );
            }
        }
        Ok(())
    }
}
