use super::{verify_with, CommandMode, DecisionMutationError};
use crate::{
    decision_mutation::{CompletedCampaign, Equivalent, Group, Scope, Unselected, SCOPE},
    process::ProcessError,
    release_check::CapturedReleaseSource,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    time::Duration,
};

const IMAGE: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const FIRST: &str = "crates/config/src/registration.rs:1:1: delete ! in check";
const SECOND: &str = "crates/config/src/registration.rs:2:1: delete ! in check";
const GROUP: Group = Group {
    label: "small",
    package: "rusterisk-config",
    files: &["crates/config/src/registration.rs"],
    tests: &["settings"],
    shards: 2,
};
const REST: Unselected = Unselected {
    files: &[
        "crates/config/src/digest_algorithms.rs",
        "crates/config/src/lib.rs",
        "crates/config/src/music_on_hold.rs",
        "crates/config/src/numbers.rs",
        "crates/config/src/numbers/routes.rs",
        "crates/config/src/registration_uri.rs",
        "crates/config/src/runtime_validation.rs",
        "crates/config/src/runtime_validation/signaling.rs",
    ],
    reason: "The fixture runs one file.",
};
const SMALL: Scope = Scope {
    groups: &[GROUP],
    unselected: &[REST],
    equivalent: &[],
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    Missed,
    Rewritten,
    WithoutReport,
    FailingBaseline,
    ChangedSource,
    #[cfg(unix)]
    Linked,
    Interrupted,
}

struct Container {
    fault: Fault,
    started: Vec<String>,
    removed: Vec<String>,
    directory: Option<PathBuf>,
    #[cfg(unix)]
    users: Vec<[Option<String>; 2]>,
}

fn exit(code: i32) -> Result<(), ProcessError> {
    #[cfg(unix)]
    let status = <ExitStatus as std::os::unix::process::ExitStatusExt>::from_raw(code << 8);
    #[cfg(windows)]
    let status = <ExitStatus as std::os::windows::process::ExitStatusExt>::from_raw(
        u32::try_from(code).map_err(io::Error::other)?,
    );
    Err(ProcessError::Status(status))
}

fn report(change: &str, summary: &str, exit: serde_json::Value) -> serde_json::Value {
    let phases = |exit: serde_json::Value| {
        [("Build", serde_json::json!("Success")), ("Test", exit)]
            .map(|(phase, status)| serde_json::json!({"phase": phase, "process_status": status}))
    };
    let baseline = phases(serde_json::json!("Success"));
    let outcomes = [
        serde_json::json!({"scenario": "Baseline", "summary": "Success", "phase_results": baseline}),
        serde_json::json!({
            "scenario": {"Mutant": {"name": change, "file": GROUP.files[0]}},
            "summary": summary, "phase_results": phases(exit)
        }),
    ];
    serde_json::json!({
        "cargo_mutants_version": "27.1.0", "end_time": "2026-12-20T00:00:00Z",
        "outcomes": outcomes
    })
}

impl Container {
    fn new(fault: Fault) -> Self {
        Self {
            fault,
            started: Vec::new(),
            removed: Vec::new(),
            directory: None,
            #[cfg(unix)]
            users: Vec::new(),
        }
    }

    fn perform(&mut self, command: &mut Command, mode: CommandMode) -> Result<(), ProcessError> {
        let arguments: Vec<String> = command
            .get_args()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();
        if mode == CommandMode::Cleanup {
            self.removed
                .push(arguments.last().cloned().unwrap_or_default());
            return Ok(());
        }
        let mount = |target: &str| {
            arguments
                .iter()
                .filter_map(|argument| argument.strip_prefix("type=bind,source="))
                .find_map(|mount| mount.strip_suffix(target))
                .map(PathBuf::from)
                .ok_or_else(|| io::Error::other("missing container mount"))
        };
        let source = mount(",target=/project,readonly")?;
        let state = mount(",target=/state")?;
        self.directory = state.parent().map(Path::to_owned);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let owner = fs::metadata(&state)?;
            let given = arguments
                .iter()
                .find_map(|argument| argument.strip_prefix("--user="));
            self.users.push([
                given.map(str::to_owned),
                Some(format!("{}:{}", owner.uid(), owner.gid())),
            ]);
        }
        let name = arguments
            .iter()
            .skip_while(|argument| *argument != "--name")
            .nth(1)
            .cloned()
            .unwrap_or_default();
        let label = ["fetch", "small-list", "small-1-of-2", "small-2-of-2"]
            .into_iter()
            .find(|label| name.ends_with(label))
            .ok_or_else(|| io::Error::other("unknown container"))?;
        self.started.push(name);
        if label == "small-list" {
            let listed = [FIRST, SECOND]
                .map(|name| serde_json::json!({"name": name, "file": GROUP.files[0]}));
            fs::write(
                state.join("small-list.txt"),
                serde_json::json!(listed).to_string(),
            )?;
            return Ok(());
        }
        if label == "fetch" {
            return Ok(());
        }
        let last = label == "small-2-of-2";
        if last && self.fault == Fault::Interrupted {
            return Err(ProcessError::Interrupted);
        }
        if last && self.fault == Fault::FailingBaseline {
            return exit(4);
        }
        if last && self.fault == Fault::ChangedSource {
            fs::write(source.join(GROUP.files[0]), b"changed")?;
        }
        if last && self.fault == Fault::WithoutReport {
            return Ok(());
        }
        let missed = match self.fault {
            Fault::Missed => last,
            Fault::Rewritten => !last,
            Fault::None
            | Fault::WithoutReport
            | Fault::FailingBaseline
            | Fault::ChangedSource
            | Fault::Interrupted => false,
            #[cfg(unix)]
            Fault::Linked => false,
        };
        let change = if last { SECOND } else { FIRST };
        let written = if missed {
            report(change, "MissedMutant", serde_json::json!("Success"))
        } else {
            report(change, "CaughtMutant", serde_json::json!({"Failure": 101}))
        };
        if last && self.fault == Fault::Rewritten {
            let caught = report(FIRST, "CaughtMutant", serde_json::json!({"Failure": 101}));
            fs::write(
                state.join("small-1-of-2/mutants.out/outcomes.json"),
                caught.to_string(),
            )?;
        }
        let directory = state.join(label).join("mutants.out");
        #[cfg(unix)]
        if last && self.fault == Fault::Linked {
            let elsewhere = state.with_file_name("elsewhere");
            fs::create_dir_all(&elsewhere)?;
            fs::create_dir_all(state.join(label))?;
            std::os::unix::fs::symlink(elsewhere, &directory)?;
        }
        fs::create_dir_all(&directory)?;
        fs::write(directory.join("outcomes.json"), written.to_string())?;
        if missed {
            exit(2)
        } else {
            Ok(())
        }
    }

    fn verify(&mut self, scope: &Scope) -> Result<CompletedCampaign, DecisionMutationError> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or(DecisionMutationError::Plan)?;
        let captured = CapturedReleaseSource::read(root).map_err(super::source_error)?;
        verify_with(scope, &captured, IMAGE, |command, budget, mode| {
            assert!(budget <= Duration::from_secs(900));
            self.perform(command, mode)
        })
    }

    fn left_nothing(&self) -> bool {
        self.directory.as_ref().is_some_and(|path| !path.exists())
    }
}

#[test]
fn a_complete_campaign_runs_every_part_once_and_leaves_no_files() -> io::Result<()> {
    let mut container = Container::new(Fault::None);
    let campaign = container.verify(&SMALL).map_err(io::Error::other)?;
    assert_eq!(campaign.noticed(), 2);
    let labels: Vec<_> = container
        .started
        .iter()
        .filter_map(|name| name.rsplit_once(['-']).map(|(_, last)| last))
        .collect();
    assert_eq!(labels, ["fetch", "list", "2", "2"]);
    assert!(container.removed.is_empty());
    assert!(container.left_nothing());
    Ok(())
}

#[test]
fn a_missed_change_names_itself_after_every_part() -> io::Result<()> {
    const HARMLESS: Scope = Scope {
        equivalent: &[Equivalent {
            file: "crates/config/src/registration.rs",
            change: "delete ! in check",
            reason: "The fixture records the change.",
        }],
        ..SMALL
    };
    let mut container = Container::new(Fault::Missed);
    let error = container
        .verify(&SMALL)
        .err()
        .map(|error| error.to_string());
    assert!(
        error.as_ref().is_some_and(|error| error.contains(SECOND)),
        "{error:?}"
    );
    assert!(container.left_nothing());
    let caught = Container::new(Fault::Missed)
        .verify(&HARMLESS)
        .map_err(io::Error::other)?;
    assert_eq!(caught.noticed(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn every_container_writes_as_the_user_of_the_state_directory() -> io::Result<()> {
    let mut container = Container::new(Fault::None);
    container.verify(&SMALL).map_err(io::Error::other)?;
    assert_eq!(container.users.len(), 4);
    for [given, expected] in container.users {
        assert_eq!(given, expected);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn only_the_calling_user_reaches_the_campaign_directory() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let parent = tempfile::tempdir()?;
    let (_, directory) = super::reserve(parent.path(), "probe").map_err(io::Error::other)?;
    let mode = fs::metadata(directory)?.permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    Ok(())
}

#[test]
fn a_later_part_never_replaces_an_earlier_report() {
    let error = Container::new(Fault::Rewritten).verify(&SMALL).err();
    let error = error.map(|error| error.to_string());
    assert!(
        error.as_ref().is_some_and(|error| error.contains(FIRST)),
        "{error:?}"
    );
}

#[test]
fn an_incomplete_part_never_completes_the_campaign() {
    for (fault, reason) in [
        (
            Fault::WithoutReport,
            "outcomes.json: the container left no report",
        ),
        (Fault::FailingBaseline, "small-2-of-2"),
        (Fault::ChangedSource, "source"),
    ] {
        let mut container = Container::new(fault);
        let error = container
            .verify(&SMALL)
            .err()
            .map(|error| error.to_string());
        assert!(
            error.as_ref().is_some_and(|error| error.contains(reason)),
            "{reason}: {error:?}"
        );
        assert!(container.left_nothing());
    }
}

#[cfg(unix)]
#[test]
fn a_report_behind_a_linked_directory_never_completes_the_campaign() {
    let mut container = Container::new(Fault::Linked);
    let error = container
        .verify(&SMALL)
        .err()
        .map(|error| error.to_string());
    assert!(
        error
            .as_ref()
            .is_some_and(|error| error.contains("not a bounded regular report")),
        "{error:?}"
    );
    assert!(container.left_nothing());
}

#[test]
fn an_interrupted_part_removes_its_own_container() {
    let mut container = Container::new(Fault::Interrupted);
    let error = container
        .verify(&SMALL)
        .err()
        .map(|error| error.to_string());
    assert!(
        error
            .as_ref()
            .is_some_and(|error| error.contains("interrupted")),
        "{error:?}"
    );
    assert_eq!(container.removed.as_slice(), &container.started[3..]);
    assert!(container.left_nothing());
}

#[test]
fn an_unrecorded_source_file_stops_the_campaign_before_a_container() {
    const PARTIAL: Scope = Scope {
        unselected: &[],
        ..SMALL
    };
    let mut container = Container::new(Fault::None);
    assert!(container.verify(&PARTIAL).is_err());
    assert!(container.started.is_empty());
    assert!(SCOPE.groups.iter().all(|group| group.shards > 0));
}
