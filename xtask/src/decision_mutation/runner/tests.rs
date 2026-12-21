use super::{
    fixture::{workspace, Container, Fault, FIRST, SECOND, SMALL},
    DecisionMutationError,
};
use crate::decision_mutation::{CompletedCampaign, Equivalent, Scope, SCOPE};
use std::{fs, io};

fn verify(
    container: &mut Container,
    scope: &Scope,
) -> Result<CompletedCampaign, DecisionMutationError> {
    container.verify(scope, &workspace()?)
}

#[cfg(unix)]
#[test]
fn a_decision_deadline_meets_the_removal_that_docker_already_performs(
) -> Result<(), DecisionMutationError> {
    use super::{super::plan::Phase, CommandMode};
    use crate::process::ProcessError;
    use std::os::unix::process::ExitStatusExt;
    let primary = "decision mutation phase fetch: process deadline exceeded".to_owned();
    let refused = || ProcessError::Status(std::process::ExitStatus::from_raw(256));
    let context = "decision mutation container cleanup failed";
    let stuck = format!("{primary}; {context}: {}", refused());
    for (removing, expected, sequence) in [
        (true, &primary, ["rm", "container", "rm"]),
        (false, &stuck, ["rm", "container", "container"]),
    ] {
        let directory = tempfile::tempdir()?;
        let state = directory.path().join("state");
        fs::create_dir(&state)?;
        let image = format!("sha256:{}", "0".repeat(64));
        let plan = super::plan_in("fixture", directory.path(), &image)?;
        let mut cleanups = Vec::new();
        let result =
            super::run_phase(
                &plan,
                Phase::Fetch,
                &state,
                &mut |command, _, mode| match mode {
                    CommandMode::Work => Err(ProcessError::Timeout),
                    CommandMode::Cleanup => {
                        let subcommand = command.get_args().next().and_then(|a| a.to_str());
                        cleanups.push(subcommand.unwrap_or_default().to_owned());
                        let accepted = match subcommand {
                            Some("container") => removing || cleanups.len() > 2,
                            _ => removing && cleanups.len() > 1,
                        };
                        accepted.then_some(()).ok_or_else(refused)
                    }
                },
            );
        assert_eq!(cleanups, sequence);
        assert_eq!(
            result.map_err(|error| error.to_string()),
            Err(expected.clone())
        );
    }
    Ok(())
}

#[test]
fn a_complete_campaign_runs_every_part_once_and_leaves_no_files() -> io::Result<()> {
    let mut container = Container::new(Fault::None);
    let campaign = verify(&mut container, &SMALL).map_err(io::Error::other)?;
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
    let error = verify(&mut container, &SMALL)
        .err()
        .map(|error| error.to_string());
    assert!(
        error.as_ref().is_some_and(|error| error.contains(SECOND)),
        "{error:?}"
    );
    assert!(container.left_nothing());
    let caught = verify(&mut Container::new(Fault::Missed), &HARMLESS).map_err(io::Error::other)?;
    assert_eq!(caught.noticed(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn every_container_writes_as_the_user_of_the_state_directory() -> io::Result<()> {
    let mut container = Container::new(Fault::None);
    verify(&mut container, &SMALL).map_err(io::Error::other)?;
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
    let error = verify(&mut Container::new(Fault::Rewritten), &SMALL).err();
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
        let error = verify(&mut container, &SMALL)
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
    let error = verify(&mut container, &SMALL)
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
    let error = verify(&mut container, &SMALL)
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
    assert!(verify(&mut container, &PARTIAL).is_err());
    assert!(container.started.is_empty());
    assert!(SCOPE.groups.iter().all(|group| group.shards > 0));
}
