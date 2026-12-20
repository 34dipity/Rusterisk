use super::{verify_with, CommandMode, DecisionMutationError};
use crate::{
    decision_mutation::{CompletedCampaign, Group, Scope, Unselected},
    process::ProcessError,
    release_check::CapturedReleaseSource,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    time::Duration,
};

pub(crate) const IMAGE: &str =
    "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
pub(crate) const FIRST: &str = "crates/config/src/registration.rs:1:1: delete ! in check";
pub(crate) const SECOND: &str = "crates/config/src/registration.rs:2:1: delete ! in check";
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
pub(crate) const SMALL: Scope = Scope {
    groups: &[GROUP],
    unselected: &[REST],
    equivalent: &[],
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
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

/// Answers each container command of a campaign without Docker.
pub(crate) struct Container {
    fault: Fault,
    pub(crate) started: Vec<String>,
    pub(crate) removed: Vec<String>,
    directory: Option<PathBuf>,
    #[cfg(unix)]
    pub(crate) users: Vec<[Option<String>; 2]>,
}

pub(crate) fn workspace() -> Result<CapturedReleaseSource, DecisionMutationError> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or(DecisionMutationError::Plan)?;
    CapturedReleaseSource::read(root).map_err(super::source_error)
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
    pub(crate) fn new(fault: Fault) -> Self {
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

    pub(crate) fn verify(
        &mut self,
        scope: &Scope,
        captured: &CapturedReleaseSource,
    ) -> Result<CompletedCampaign, DecisionMutationError> {
        verify_with(scope, captured, IMAGE, |command, budget, mode| {
            assert!(budget <= Duration::from_secs(900));
            self.perform(command, mode)
        })
    }

    pub(crate) fn left_nothing(&self) -> bool {
        self.directory.as_ref().is_some_and(|path| !path.exists())
    }
}
