use super::{DecisionMutationError, Equivalent, Group};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const TOOL_VERSION: &str = "27.1.0";

#[derive(Deserialize)]
struct Mutant {
    name: String,
    file: String,
}

#[derive(Deserialize)]
struct Report {
    cargo_mutants_version: String,
    end_time: Option<String>,
    outcomes: Vec<Outcome>,
}

#[derive(Deserialize)]
struct Outcome {
    scenario: Scenario,
    summary: Summary,
    phase_results: Vec<PhaseResult>,
}

#[derive(Deserialize)]
enum Scenario {
    Baseline,
    Mutant(Mutant),
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
enum Summary {
    Success,
    CaughtMutant,
    MissedMutant,
    Unviable,
    Failure,
    Timeout,
}

#[derive(Deserialize)]
struct PhaseResult {
    phase: Phase,
    process_status: Exit,
}

#[derive(Deserialize, PartialEq, Eq)]
enum Phase {
    Check,
    Build,
    Test,
}

#[derive(Deserialize)]
enum Exit {
    Success,
    Failure(i32),
    Timeout,
    Signalled(i32),
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Observed {
    TestsPassed,
    TestFailed,
    BuildFailed,
    Stopped(i32),
    Unfinished,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Caught,
    Unviable,
    Missed,
}

fn observed(results: &[PhaseResult]) -> Observed {
    match results {
        [PhaseResult {
            phase: Phase::Build,
            process_status: Exit::Failure(code),
        }] if *code != 0 => Observed::BuildFailed,
        [PhaseResult {
            phase: Phase::Build,
            process_status: Exit::Success,
        }, PhaseResult {
            phase: Phase::Test,
            process_status,
        }] => match process_status {
            Exit::Success => Observed::TestsPassed,
            Exit::Failure(code) if *code != 0 => Observed::TestFailed,
            Exit::Signalled(signal) => Observed::Stopped(*signal),
            Exit::Failure(_) | Exit::Timeout | Exit::Other => Observed::Unfinished,
        },
        _ => Observed::Unfinished,
    }
}

/// Every change that cargo-mutants generates for one group.
pub struct Inventory {
    names: BTreeSet<String>,
}

impl Inventory {
    pub fn read(group: &Group, listed: &[u8]) -> Result<Self, DecisionMutationError> {
        let refuse =
            |reason: String| DecisionMutationError::Inventory(format!("{}: {reason}", group.label));
        if listed.is_empty() {
            return Err(refuse("no changes were listed".into()));
        }
        let listed: Vec<Mutant> =
            serde_json::from_slice(listed).map_err(DecisionMutationError::Json)?;
        if listed.is_empty() {
            return Err(refuse("no changes were listed".into()));
        }
        let mut names = BTreeSet::new();
        for mutant in listed {
            if !group.files.contains(&mutant.file.as_str()) {
                return Err(refuse(format!("{}: unselected file", mutant.name)));
            }
            if names.contains(&mutant.name) {
                return Err(refuse(format!("{}: listed twice", mutant.name)));
            }
            names.insert(mutant.name);
        }
        Ok(Self { names })
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// The collected reports for one inventory.
pub struct Campaign<'inventory> {
    inventory: &'inventory Inventory,
    verdicts: BTreeMap<String, Verdict>,
}

fn refuse(change: &str, reason: &str) -> DecisionMutationError {
    DecisionMutationError::Results(format!("{change}: {reason}"))
}

impl<'inventory> Campaign<'inventory> {
    pub fn new(inventory: &'inventory Inventory) -> Self {
        Self {
            inventory,
            verdicts: BTreeMap::new(),
        }
    }

    pub fn add(&mut self, report: &[u8]) -> Result<(), DecisionMutationError> {
        let report: Report = serde_json::from_slice(report).map_err(DecisionMutationError::Json)?;
        if report.cargo_mutants_version != TOOL_VERSION
            || report.end_time.is_none_or(|time| time.is_empty())
        {
            return Err(refuse("report", "unfinished or from another tool version"));
        }
        let mut outcomes = report.outcomes.into_iter();
        let unchanged = outcomes.next().is_some_and(|first| {
            matches!(first.scenario, Scenario::Baseline)
                && first.summary == Summary::Success
                && observed(&first.phase_results) == Observed::TestsPassed
        });
        if !unchanged {
            return Err(refuse("report", "the unchanged tests did not pass first"));
        }
        for outcome in outcomes {
            let Scenario::Mutant(mutant) = outcome.scenario else {
                return Err(refuse("report", "the unchanged tests ran twice"));
            };
            let name = mutant.name;
            let verdict = match (outcome.summary, observed(&outcome.phase_results)) {
                (Summary::CaughtMutant, Observed::TestFailed) => Verdict::Caught,
                (Summary::Unviable, Observed::BuildFailed) => Verdict::Unviable,
                (Summary::MissedMutant, Observed::TestsPassed) => Verdict::Missed,
                (_, Observed::Stopped(signal)) => {
                    return Err(refuse(&name, &format!("signal {signal} stopped the tests")))
                }
                (
                    Summary::Success
                    | Summary::CaughtMutant
                    | Summary::MissedMutant
                    | Summary::Unviable
                    | Summary::Failure
                    | Summary::Timeout,
                    _,
                ) => return Err(refuse(&name, "no test decided the change")),
            };
            if !self.inventory.names.contains(&name) {
                return Err(refuse(&name, "the list doesn't contain the change"));
            }
            if self.verdicts.contains_key(&name) {
                return Err(refuse(&name, "two reports contain the change"));
            }
            self.verdicts.insert(name, verdict);
        }
        Ok(())
    }

    /// Returns the number of changes that a test noticed.
    pub fn finish(self, equivalent: &[Equivalent]) -> Result<usize, DecisionMutationError> {
        for name in &self.inventory.names {
            if !self.verdicts.contains_key(name) {
                return Err(refuse(name, "no report contains the change"));
            }
        }
        let mut missed: Vec<&str> = self
            .verdicts
            .iter()
            .filter(|(_, verdict)| **verdict == Verdict::Missed)
            .map(|(name, _)| name.as_str())
            .collect();
        for entry in equivalent {
            let position = missed.iter().position(|name| {
                name.strip_prefix(entry.file)
                    .is_some_and(|rest| rest.ends_with(&format!(": {}", entry.change)))
            });
            let Some(position) = position else {
                return Err(refuse(
                    entry.change,
                    "a test notices the recorded harmless change",
                ));
            };
            missed.remove(position);
        }
        if !missed.is_empty() {
            return Err(refuse(&missed.join("\n"), "no test notices the change"));
        }
        Ok(self
            .verdicts
            .values()
            .filter(|verdict| **verdict == Verdict::Caught)
            .count())
    }
}
