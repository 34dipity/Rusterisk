use super::{
    runner::{remove_interrupted, write_new},
    snapshot::{read_bounded, Snapshot},
    validate_field_execution, AssuranceError, CoreAssurancePlan, FieldMutation, Phase,
};
use crate::process::{run, run_as_owner, ProcessError};
use std::path::Path;

pub(super) fn preview(
    plan: &CoreAssurancePlan,
    directory: &Path,
    state: &Path,
) -> Result<(), AssuranceError> {
    println!("mutation supplements: 2 source-bound field mutations; native build success and complete test failures required");
    for mutation in FieldMutation::ALL {
        let source = directory.join(mutation.label());
        let plan = CoreAssurancePlan::new(
            &plan.identity,
            source.to_str().ok_or(AssuranceError::Plan)?,
            state.to_str().ok_or(AssuranceError::Plan)?,
            plan.image.as_str(),
        )?;
        for phase in [Phase::FieldBuild(mutation), Phase::FieldTests(mutation)] {
            let step = plan.step(phase);
            println!(
                "phase={} budget={}s docker {}",
                phase.label(),
                step.budget.as_secs(),
                step.arguments.join(" ")
            );
            let step = plan.cleanup(phase);
            println!(
                "interruption cleanup: budget={}s docker {}",
                step.budget.as_secs(),
                step.arguments.join(" ")
            );
        }
    }
    Ok(())
}

/// Runs the command of a field mutation phase, and removes the container of an interrupted run.
fn run_field_command(
    plan: &CoreAssurancePlan,
    phase: Phase,
    command: &mut std::process::Command,
    mut perform: impl FnMut(&mut std::process::Command, std::time::Duration) -> Result<(), ProcessError>,
) -> Result<Result<(), ProcessError>, AssuranceError> {
    let started = std::time::Instant::now();
    let result = perform(command, plan.step(phase).budget);
    println!(
        "phase={} elapsed={:.3}s",
        phase.label(),
        started.elapsed().as_secs_f64()
    );
    if matches!(&result, Err(ProcessError::Io(_) | ProcessError::Timeout)) {
        let cleanup = remove_interrupted(&plan.cleanup(phase), &mut perform);
        if let Err(cleanup) = cleanup {
            return Err(AssuranceError::Cleanup {
                operation: result.err().ok_or(AssuranceError::Plan)?.to_string(),
                cleanup,
            });
        }
    }
    Ok(result)
}

pub(super) fn execute(
    snapshot: &Snapshot,
    plan: &CoreAssurancePlan,
    directory: &Path,
    state: &Path,
) -> Result<(), AssuranceError> {
    for mutation in FieldMutation::ALL {
        let source = directory.join(mutation.label());
        std::fs::create_dir(&source)?;
        for file in &snapshot.files {
            if file.path.starts_with("src") || file.path.starts_with("tests") {
                if file.path == Path::new("src/lib.rs") {
                    let original =
                        std::str::from_utf8(&file.bytes).map_err(|_| AssuranceError::Plan)?;
                    write_new(
                        &source.join(&file.path),
                        mutation.apply(original)?.as_bytes(),
                    )?;
                } else {
                    write_new(&source.join(&file.path), &file.bytes)?;
                }
            } else if file.path == Path::new("assurance/Cargo.lock") {
                write_new(&source.join("Cargo.lock"), &file.bytes)?;
            }
        }
        write_new(&source.join("Cargo.toml"), snapshot.normalized.as_bytes())?;
        let field_plan = CoreAssurancePlan::new(
            &plan.identity,
            source.to_str().ok_or(AssuranceError::Plan)?,
            state.to_str().ok_or(AssuranceError::Plan)?,
            plan.image.as_str(),
        )?;
        for phase in [Phase::FieldBuild(mutation), Phase::FieldTests(mutation)] {
            let step = field_plan.step(phase);
            let path = state.join(format!("{}.txt", phase.label()));
            let capture = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            let mut command = run_as_owner(&step.arguments, state)?;
            command.stdout(capture);
            let result = run_field_command(&field_plan, phase, &mut command, run)?;
            match phase {
                Phase::FieldBuild(_) => result?,
                Phase::FieldTests(_) => {
                    if !matches!(&result, Err(ProcessError::Status(status)) if status.code() == Some(101))
                    {
                        return Err(match result {
                            Err(error) => AssuranceError::Process(error),
                            Ok(()) => AssuranceError::Results,
                        });
                    }
                    let bytes = read_bounded(&path, 4 * 1024 * 1024)?;
                    validate_field_execution(&bytes, &snapshot.tests, snapshot.targets.len())?;
                    println!("field mutation caught: {}", mutation.label());
                }
                Phase::MiriSetup
                | Phase::MiriInventory
                | Phase::MiriTests
                | Phase::MutationInventory
                | Phase::Mutations => return Err(AssuranceError::Plan),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// A field mutation phase that Docker interrupts reports its own failure alone, and a remaining container adds the refusal.
    #[cfg(unix)]
    #[test]
    fn an_interrupted_field_phase_reports_its_failure_beside_a_remaining_container(
    ) -> Result<(), super::AssuranceError> {
        use super::{AssuranceError, CoreAssurancePlan, FieldMutation, Phase};
        use crate::process::ProcessError;
        use std::os::unix::process::ExitStatusExt;
        let image = "registry.example/core-assurance@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let plan = CoreAssurancePlan::new("fixture", "/core", "/state", image)?;
        let refused = || ProcessError::Status(std::process::ExitStatus::from_raw(256));
        let primary = ProcessError::Timeout.to_string();
        let remaining = format!("{primary}; assurance cleanup failed: {}", refused());
        for mutation in FieldMutation::ALL {
            for phase in [Phase::FieldBuild(mutation), Phase::FieldTests(mutation)] {
                let (step, cleanup) = (plan.step(phase), plan.cleanup(phase));
                for (removing, expected) in [(true, &primary), (false, &remaining)] {
                    let mut calls = Vec::new();
                    let mut command = std::process::Command::new("docker");
                    let command = command.args(&step.arguments);
                    let outcome =
                        super::run_field_command(&plan, phase, command, |command, budget| {
                            let arguments =
                                command.get_args().map(|a| a.to_string_lossy().into_owned());
                            let arguments = arguments.collect::<Vec<_>>();
                            let container =
                                arguments.first().is_some_and(|first| first == "container");
                            calls.push((arguments, budget));
                            let accepted = match calls.len() {
                                1 => return Err(ProcessError::Timeout),
                                count if container => removing || count > 3,
                                count => removing && count > 2,
                            };
                            accepted.then_some(()).ok_or_else(refused)
                        });
                    let outcome =
                        outcome.and_then(|result| result.map_err(AssuranceError::Process));
                    assert_eq!(
                        (outcome.map_err(|error| error.to_string()), calls.len()),
                        (Err(expected.clone()), 4)
                    );
                    let started = (step.arguments.clone(), step.budget);
                    let removed = (cleanup.arguments.clone(), cleanup.budget);
                    assert_eq!(calls.get(..2), Some(&[started, removed][..]));
                }
            }
        }
        Ok(())
    }
}
