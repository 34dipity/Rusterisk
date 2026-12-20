use super::produce_with;
use crate::{
    decision_mutation::{
        fixture::{workspace, Container, Fault, IMAGE, SMALL},
        DecisionMutationError,
    },
    release_check::CapturedReleaseSource,
};
use std::{fs, io, path::Path};

const REPORTS: [&str; 3] = ["small-1-of-2", "small-2-of-2", "small-list"];

fn produce<'source>(
    captured: &'source CapturedReleaseSource,
    destination: &Path,
    fault: Fault,
) -> Result<super::DecisionMutationOutcome<'source>, DecisionMutationError> {
    produce_with(captured, IMAGE, destination, || {
        Container::new(fault).verify(&SMALL, captured)
    })
}

fn using(
    operation: impl FnOnce(&CapturedReleaseSource, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let captured = workspace().map_err(io::Error::other)?;
    let parent = tempfile::tempdir()?;
    operation(&captured, &fs::canonicalize(parent.path())?)
}

#[test]
fn a_complete_campaign_keeps_its_source_and_each_report() -> io::Result<()> {
    using(|captured, parent| {
        let artifact = parent.join("decisions");
        let outcome = produce(captured, &artifact, Fault::None).map_err(io::Error::other)?;
        assert_eq!(outcome.image(), IMAGE);
        assert!(outcome.inputs().eq(captured.files()));
        captured
            .check(&artifact.join("native/release-source"))
            .map_err(io::Error::other)?;
        let mut reports = Vec::new();
        for entry in fs::read_dir(artifact.join("native/reports"))? {
            let path = entry?.path();
            let _: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
            reports.extend(
                path.file_stem()
                    .map(|name| name.to_string_lossy().into_owned()),
            );
        }
        reports.sort();
        assert_eq!(reports, REPORTS);
        assert_eq!(fs::read_dir(parent)?.count(), 1);
        Ok(())
    })
}

#[test]
fn an_incomplete_campaign_leaves_no_artifact() -> io::Result<()> {
    using(|captured, parent| {
        for fault in [Fault::Missed, Fault::WithoutReport, Fault::Interrupted] {
            assert!(produce(captured, &parent.join("decisions"), fault).is_err());
            assert_eq!(fs::read_dir(parent)?.count(), 0);
        }
        Ok(())
    })
}

#[test]
fn a_campaign_never_starts_without_a_free_destination_and_a_pinned_image() -> io::Result<()> {
    using(|captured, parent| {
        let artifact = parent.join("decisions");
        let unstarted = || Err(DecisionMutationError::Results("started".to_owned()));
        let refused = |image: &str| {
            let error = produce_with(captured, image, &artifact, unstarted).err();
            error.is_some_and(|error| !error.to_string().contains("started"))
        };
        assert!(refused("rusterisk-input-verification:latest"));
        fs::create_dir(&artifact)?;
        assert!(refused(IMAGE));
        assert_eq!(fs::read_dir(parent)?.count(), 1);
        Ok(())
    })
}
