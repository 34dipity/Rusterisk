use std::io;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

mod request;
pub use request::{CommandField, CommandRequestError, CommandStream, SupervisedCommand};

pub(crate) fn cargo_path(path: &Path) -> io::Result<&Path> {
    #[cfg(windows)]
    if matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::VerbatimDisk(_)))
    {
        return path
            .to_str()
            .and_then(|value| value.strip_prefix(r"\\?\"))
            .map(Path::new)
            .ok_or_else(|| io::Error::other("Windows Cargo path is not a UTF-8 drive path"));
    }
    Ok(path)
}

pub(crate) fn scope_captured_tools(
    command: &mut Command,
    source: &Path,
    profile: &Path,
) -> io::Result<()> {
    let ceiling = source
        .parent()
        .ok_or_else(|| io::Error::other("captured source needs a parent directory"))?;
    let ceiling = std::env::join_paths([ceiling]).map_err(io::Error::other)?;
    command
        .current_dir(source)
        .env("MISE_TRUSTED_CONFIG_PATHS", source)
        .env("MISE_CEILING_PATHS", ceiling)
        .env("MISE_GLOBAL_CONFIG_FILE", profile)
        .env("MISE_SYSTEM_CONFIG_FILE", profile)
        .env_remove("MISE_CONFIG_FILE")
        .env_remove("MISE_ENV")
        .env_remove("CARGO_TARGET_DIR")
        .env("CARGO_BUILD_JOBS", "1")
        .env("RUST_TEST_THREADS", "1");
    Ok(())
}

#[derive(Debug)]
pub enum ProcessError {
    Io(std::io::Error),
    Status(ExitStatus),
    Timeout,
    InvalidBudget,
    InvalidOutput,
    Interrupted,
    UnsupportedSupervision,
    Cleanup { operation: String, cleanup: String },
}

impl From<std::io::Error> for ProcessError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl std::fmt::Display for ProcessError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "process failed: {error}"),
            Self::Status(status) => write!(formatter, "process failed: {status}"),
            Self::Timeout => formatter.write_str("process deadline exceeded"),
            Self::InvalidBudget => formatter.write_str("process budget must be positive"),
            Self::InvalidOutput => formatter.write_str("invalid bounded process output"),
            Self::Interrupted => formatter.write_str("process interrupted"),
            Self::UnsupportedSupervision => {
                formatter.write_str("process tree supervision is unavailable on this platform")
            }
            Self::Cleanup { operation, cleanup } => {
                write!(formatter, "{operation}; process cleanup failed: {cleanup}")
            }
        }
    }
}

impl std::error::Error for ProcessError {}

fn stop(child: &mut Child) -> Result<(), ProcessError> {
    if let Err(error) = child.kill() {
        if child.try_wait()?.is_none() {
            return Err(ProcessError::Io(error));
        }
    }
    child.wait()?;
    Ok(())
}

/// Starts a container as the user who owns the directory of its results.
/// Without capabilities, Linux also keeps root out of a directory of another user.
pub(crate) fn run_as_owner(arguments: &[String], results: &Path) -> io::Result<Command> {
    let mut command = Command::new("docker");
    command.args(as_owner(arguments, results)?);
    Ok(command)
}

pub(crate) fn as_owner(arguments: &[String], results: &Path) -> io::Result<Vec<String>> {
    let (subcommand, options) = arguments.split_at(arguments.len().min(1));
    let user = user(results)?.into_iter().collect::<Vec<_>>();
    Ok([subcommand, &user, options].concat())
}

#[cfg(unix)]
fn user(results: &Path) -> io::Result<Option<String>> {
    use std::os::unix::fs::MetadataExt;
    let owner = std::fs::metadata(results)?;
    Ok(Some(format!("--user={}:{}", owner.uid(), owner.gid())))
}

#[cfg(not(unix))]
fn user(results: &Path) -> io::Result<Option<String>> {
    std::fs::metadata(results).map(|_| None)
}

/// Reaps one child without process group or signal supervision.
pub fn run(command: &mut Command, budget: Duration) -> Result<(), ProcessError> {
    let deadline = Instant::now()
        .checked_add(budget)
        .filter(|_| !budget.is_zero())
        .ok_or(ProcessError::InvalidBudget)?;
    let mut child = command.stdin(Stdio::null()).spawn()?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(())
                } else {
                    Err(ProcessError::Status(status))
                }
            }
            Ok(None) => {}
            Err(error) => {
                stop(&mut child)?;
                return Err(ProcessError::Io(error));
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            stop(&mut child)?;
            return Err(ProcessError::Timeout);
        }
        std::thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

const REMOVAL_ATTEMPTS: usize = 20;
/// Separates the removal attempts while Docker finishes its own removal.
pub(crate) const REMOVAL_PAUSE: Duration = Duration::from_millis(500);

/// Builds a `docker` command whose standard output goes to `output` when a removal asks for a report.
pub(crate) fn docker_command(arguments: &[String], output: Option<std::fs::File>) -> Command {
    let mut command = Command::new("docker");
    command.args(arguments);
    if let Some(output) = output {
        command.stdout(output);
    }
    command
}

/// Names the state that Docker reports while its `--rm` option removes a container.
const REMOVING: &[u8] = b"removing";

/// Removes a container that the `--rm` option can already remove.
/// Docker refuses a forced removal while its own removal runs, and reports success once the container is absent.
/// A refused removal repeats only while an inspection reports that Docker removes the container, and any other reported state ends the removal at once.
/// The inspection writes its report into `reports`.
/// A failed inspection leads to one final removal, which succeeds for an absent container and repeats the refusal of an unreachable daemon.
pub(crate) fn remove_container(
    removal: &[String],
    reports: &Path,
    mut docker: impl FnMut(&[String], Option<std::fs::File>) -> Result<(), ProcessError>,
    mut pause: impl FnMut(),
) -> Result<(), ProcessError> {
    let name = removal.last().ok_or(ProcessError::InvalidOutput)?;
    let inspection = [
        "container",
        "inspect",
        "--format",
        "{{.State.Status}}",
        name,
    ]
    .map(str::to_owned);
    let report = reports.join(format!("{name}-inspection.txt"));
    let mut removed = docker(removal, None);
    for _ in 1..REMOVAL_ATTEMPTS {
        if !matches!(removed, Err(ProcessError::Status(_))) {
            break;
        }
        if docker(&inspection, Some(std::fs::File::create(&report)?)).is_err() {
            return docker(removal, None);
        }
        let mut state = Vec::new();
        io::Read::read_to_end(
            &mut io::Read::take(std::fs::File::open(&report)?, 64),
            &mut state,
        )?;
        if state.trim_ascii() != REMOVING {
            break;
        }
        pause();
        removed = docker(removal, None);
    }
    removed
}

/// Fails an inspection unless Docker reports the removal that its `--rm` option performs.
/// Docker 29.8.2 exits with status 1 when the template reaches the missing field, so the exit status carries the state.
const REMOVAL_IN_PROGRESS: &str = r#"{{if ne .State.Status "removing"}}{{.NotRemoving}}{{end}}"#;

/// Removes a container that the `--rm` option can already remove.
/// Docker refuses a forced removal while its own removal runs, and reports success once the container is absent.
/// A refused removal repeats only while an inspection succeeds, which happens only during Docker's own removal.
/// A failed inspection leads to one final removal, which succeeds for an absent container and repeats the refusal of a remaining container or an unreachable daemon.
pub(crate) fn settle_container_removal(
    removal: &[String],
    mut docker: impl FnMut(&[String]) -> Result<(), ProcessError>,
    mut pause: impl FnMut(),
) -> Result<(), ProcessError> {
    let name = removal.last().ok_or(ProcessError::InvalidOutput)?;
    let inspection = [
        "container",
        "inspect",
        "--format",
        REMOVAL_IN_PROGRESS,
        name,
    ]
    .map(str::to_owned);
    let mut removed = docker(removal);
    for _ in 1..REMOVAL_ATTEMPTS {
        if !matches!(removed, Err(ProcessError::Status(_))) {
            break;
        }
        if docker(&inspection).is_err() {
            return docker(removal);
        }
        pause();
        removed = docker(removal);
    }
    removed
}

mod supervisor;
pub use supervisor::CommandSupervisor;
#[cfg(any(unix, windows))]
pub use supervisor::RunningCommand;
#[cfg(windows)]
pub use supervisor::{signal_owned_console, WINDOWS_CONSOLE_SIGNAL_COMMAND};

#[cfg(test)]
mod tests {
    /// A refused removal repeats only while Docker's exit status reports its own removal.
    #[cfg(unix)]
    #[test]
    fn a_refused_removal_repeats_only_while_the_inspection_succeeds() {
        use super::ProcessError;
        use std::os::unix::process::ExitStatusExt;

        #[derive(Clone, Copy)]
        enum Reply {
            Done,
            Refused,
            Late,
        }
        let reply = |reply: Reply| match reply {
            Reply::Done => Ok(()),
            Reply::Refused => Err(ProcessError::Status(std::process::ExitStatus::from_raw(
                256,
            ))),
            Reply::Late => Err(ProcessError::Timeout),
        };
        let removal = ["rm", "--force", "box"].map(str::to_owned);
        let run = |removals: &[Reply], inspections: &[Reply]| {
            let (mut commands, mut pauses, mut removed, mut inspected) = (Vec::new(), 0, 0, 0);
            let outcome = super::settle_container_removal(
                &removal,
                |arguments| {
                    commands.push(arguments.join(" "));
                    let (count, replies) = if arguments == removal {
                        (&mut removed, removals)
                    } else {
                        (&mut inspected, inspections)
                    };
                    *count += 1;
                    reply(replies[(*count - 1).min(replies.len() - 1)])
                },
                || pauses += 1,
            );
            (outcome.map_err(|error| error.to_string()), commands, pauses)
        };
        let rm = "rm --force box";
        let inspect = r#"container inspect --format {{if ne .State.Status "removing"}}{{.NotRemoving}}{{end}} box"#;
        let refusal = reply(Reply::Refused).map_err(|error| error.to_string());
        let repeated = Vec::from([rm, inspect, rm].map(str::to_owned));
        let removing = run(&[Reply::Refused, Reply::Done], &[Reply::Done]);
        assert_eq!(removing, (Ok(()), repeated.clone(), 1));
        let absent = run(&[Reply::Refused, Reply::Done], &[Reply::Refused]);
        assert_eq!(absent, (Ok(()), repeated.clone(), 0));
        let stuck = run(&[Reply::Refused], &[Reply::Refused]);
        assert_eq!(stuck, (refusal.clone(), repeated, 0));
        assert_eq!(run(&[Reply::Late], &[Reply::Done]).1, [rm]);
        let (outcome, commands, pauses) = run(&[Reply::Refused], &[Reply::Done]);
        assert_eq!((outcome, commands.len(), pauses), (refusal, 39, 19));
        let empty = super::settle_container_removal(&[], |_| Ok(()), || ());
        assert_eq!(
            empty.map_err(|error| error.to_string()),
            Err(ProcessError::InvalidOutput.to_string())
        );
    }

    /// A refused removal repeats only while the inspection reports the removal that Docker performs.
    #[cfg(unix)]
    #[test]
    fn a_refused_removal_repeats_only_while_docker_removes_the_container() -> std::io::Result<()> {
        use super::ProcessError;
        use std::{io::Write, os::unix::process::ExitStatusExt};

        #[derive(Clone, Copy)]
        enum Reply {
            Done,
            Refused,
            Late,
            Reported(&'static str),
        }
        let refused = || ProcessError::Status(std::process::ExitStatus::from_raw(256));
        let reports = tempfile::tempdir()?;
        let removal = ["rm", "--force", "box"].map(str::to_owned);
        let run = |removals: &[Reply], inspections: &[Reply]| {
            let (mut commands, mut pauses, mut removed, mut inspected) = (Vec::new(), 0, 0, 0);
            let outcome = super::remove_container(
                &removal,
                reports.path(),
                |arguments, output| {
                    commands.push(arguments.join(" "));
                    let (count, replies) = if arguments == removal {
                        (&mut removed, removals)
                    } else {
                        (&mut inspected, inspections)
                    };
                    *count += 1;
                    match (replies[(*count - 1).min(replies.len() - 1)], output) {
                        (Reply::Done, _) => Ok(()),
                        (Reply::Refused, _) => Err(refused()),
                        (Reply::Late, _) => Err(ProcessError::Timeout),
                        (Reply::Reported(state), Some(mut output)) => {
                            Ok(writeln!(output, "{state}")?)
                        }
                        (Reply::Reported(_), None) => Err(ProcessError::InvalidOutput),
                    }
                },
                || pauses += 1,
            );
            (outcome.map_err(|error| error.to_string()), commands, pauses)
        };
        let (rm, inspect) = (
            "rm --force box",
            "container inspect --format {{.State.Status}} box",
        );
        let refusal = Err(refused().to_string());
        let repeated = Vec::from([rm, inspect, rm].map(str::to_owned));
        let removing = Reply::Reported("removing");
        let finished = run(&[Reply::Refused, Reply::Done], &[removing]);
        assert_eq!(finished, (Ok(()), repeated.clone(), 1));
        let absent = run(&[Reply::Refused, Reply::Done], &[Reply::Refused]);
        assert_eq!(absent, (Ok(()), repeated.clone(), 0));
        let unreachable = run(&[Reply::Refused], &[Reply::Refused]);
        assert_eq!(unreachable, (refusal.clone(), repeated, 0));
        let stuck = run(&[Reply::Refused], &[Reply::Reported("dead")]);
        assert_eq!(
            stuck,
            (refusal.clone(), [rm, inspect].map(str::to_owned).into(), 0)
        );
        assert_eq!(run(&[Reply::Late], &[removing]).1, [rm]);
        let (outcome, commands, pauses) = run(&[Reply::Refused], &[removing]);
        assert_eq!((outcome, commands.len(), pauses), (refusal, 39, 19));
        let empty = super::remove_container(&[], reports.path(), |_, _| Ok(()), || ());
        assert_eq!(
            empty.map_err(|error| error.to_string()),
            Err(ProcessError::InvalidOutput.to_string())
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_container_runs_as_the_owner_of_its_results() -> std::io::Result<()> {
        use std::os::unix::fs::MetadataExt;

        let results = tempfile::tempdir()?;
        let owner = std::fs::metadata(results.path())?;
        let arguments = ["run", "--rm", "image"].map(str::to_owned);
        let command = super::run_as_owner(&arguments, results.path())?;
        let user = format!("--user={}:{}", owner.uid(), owner.gid());
        let started: Vec<_> = command.get_args().collect();
        assert_eq!(command.get_program(), "docker");
        assert_eq!(started, ["run", user.as_str(), "--rm", "image"]);
        let missing = results.path().join("missing");
        assert!(super::run_as_owner(&arguments, &missing).is_err());
        Ok(())
    }

    /// Only a removal and the version query may start `docker` without the user of the results.
    /// A removal names its cleanup step or runs inside `remove_container`.
    #[test]
    fn verification_containers_start_through_the_shared_helper() -> std::io::Result<()> {
        let sources = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut directories = [
            "browser",
            "core_assurance",
            "core_miri",
            "core_mutation",
            "core_proofs",
            "decision_mutation",
            "input_fuzz",
            "native_sanitizers",
        ]
        .map(|module| sources.join(module))
        .to_vec();
        let mut direct = Vec::new();
        while let Some(directory) = directories.pop() {
            for entry in std::fs::read_dir(directory)? {
                let path = entry?.path();
                if path.is_dir() {
                    if !path.ends_with("tests") {
                        directories.push(path);
                    }
                    continue;
                }
                let text = std::fs::read_to_string(&path)?;
                let lines: Vec<_> = text.lines().collect();
                for (index, line) in lines.iter().enumerate() {
                    let nearby = lines.iter().skip(index.saturating_sub(2)).take(4);
                    let mut repeated = lines.iter().skip(index.saturating_sub(4)).take(4);
                    let starts = ["Command::new(\"docker\")", "docker_command("];
                    if starts.iter().any(|start| line.contains(start))
                        && !nearby.into_iter().any(|line| {
                            line.contains("cleanup") || line.contains("Tool::Docker =>")
                        })
                        && !repeated.any(|line| line.contains("remove_container("))
                    {
                        direct.push(format!("{}:{}", path.display(), index + 1));
                    }
                }
            }
        }
        assert_eq!(
            direct,
            Vec::<String>::new(),
            "start each container through run_as_owner, or remove it inside remove_container"
        );
        Ok(())
    }
}
