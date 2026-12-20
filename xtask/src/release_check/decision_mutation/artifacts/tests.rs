use super::{produce_with, read_with};
use crate::{
    decision_mutation::{
        fixture::{workspace, Container, Fault, IMAGE, SECOND, SMALL},
        DecisionMutationError, Scope,
    },
    reference::ImageIdentity,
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

/// Writes the list of files again, so that only the judgement can refuse the change.
fn relist(artifact: &Path) -> io::Result<()> {
    fs::remove_file(artifact.join(super::METADATA))?;
    let image = ImageIdentity::parse(IMAGE).ok_or_else(|| io::Error::other("fixture image"))?;
    super::list(artifact, &image).map_err(io::Error::other)
}

#[test]
fn a_retained_campaign_is_judged_again() -> io::Result<()> {
    type Change = (&'static str, fn(&Path) -> io::Result<()>);
    const CHANGES: [Change; 5] = [
        ("small-2-of-2", |artifact| {
            fs::remove_file(artifact.join("native/reports/small-2-of-2.json"))
        }),
        ("small-list.txt", |artifact| {
            fs::write(artifact.join("native/reports/small-list.txt"), "")
        }),
        ("small-3-of-3", |artifact| {
            fs::write(artifact.join("native/reports/small-3-of-3.json"), "{}")
        }),
        (SECOND, |artifact| {
            let path = artifact.join("native/reports/small-2-of-2.json");
            let report = fs::read_to_string(&path)?
                .replace("CaughtMutant", "MissedMutant")
                .replace("{\"Failure\":101}", "\"Success\"");
            fs::write(path, report)
        }),
        ("source", |artifact| {
            fs::write(artifact.join("native/release-source/justfile"), "")
        }),
    ];
    using(|captured, parent| {
        for (index, (reason, change)) in CHANGES.into_iter().enumerate() {
            let artifact = parent.join(format!("decisions-{index}"));
            produce(captured, &artifact, Fault::None).map_err(io::Error::other)?;
            let read = || read_with(&SMALL, captured, &artifact, IMAGE);
            let retained = read().map_err(io::Error::other)?;
            assert_eq!(retained.image(), IMAGE);
            assert!(retained.inputs().eq(captured.files()));
            change(&artifact)?;
            let unlisted = read().err().map(|error| error.to_string());
            assert!(unlisted.is_some(), "{reason}");
            relist(&artifact)?;
            let error = read().err().map(|error| error.to_string());
            let named = error.as_ref().map(|error| error.contains(reason));
            assert_eq!(named, Some(true), "{reason}: {error:?}");
        }
        Ok(())
    })
}

#[test]
fn a_retained_campaign_belongs_to_one_format_check_and_image() -> io::Result<()> {
    using(|captured, parent| {
        let artifact = parent.join("decisions");
        produce(captured, &artifact, Fault::None).map_err(io::Error::other)?;
        let path = artifact.join(super::METADATA);
        let metadata = fs::read_to_string(&path)?;
        let another = format!("sha256:{}", "a".repeat(64));
        for (current, other) in [
            ("format = 1", "format = 2"),
            ("\"decision-mutation\"", "\"core-mutation\""),
            (IMAGE, &another),
        ] {
            let changed = metadata.replacen(current, other, 1);
            assert_ne!(changed, metadata, "{current}");
            fs::write(&path, changed)?;
            let error = read_with(&SMALL, captured, &artifact, IMAGE).err();
            assert!(
                error.is_some_and(|error| error.to_string().contains("another format")),
                "{current}"
            );
        }
        Ok(())
    })
}

#[test]
fn a_retained_campaign_covers_every_source_file_of_its_scope() -> io::Result<()> {
    const PARTIAL: Scope = Scope {
        unselected: &[],
        ..SMALL
    };
    using(|captured, parent| {
        let artifact = parent.join("decisions");
        produce(captured, &artifact, Fault::None).map_err(io::Error::other)?;
        let error = read_with(&PARTIAL, captured, &artifact, IMAGE).err();
        assert!(error.is_some_and(|error| error.to_string().contains("crates/config/src/")));
        Ok(())
    })
}

#[test]
fn a_tool_judges_only_a_source_with_its_own_scope() -> io::Result<()> {
    using(|captured, parent| {
        let source = parent.join("source");
        captured
            .write(&source, &parent.join("browser"))
            .map_err(io::Error::other)?;
        let path = source.join("xtask/src/decision_mutation/scope.rs");
        let scope = fs::read_to_string(&path)?;
        fs::write(&path, format!("{scope}\n"))?;
        let candidate = CapturedReleaseSource::read(&source).map_err(io::Error::other)?;
        let artifact = parent.join("decisions");
        let started = produce(&candidate, &parent.join("started"), Fault::None);
        let campaign = Container::new(Fault::None)
            .verify(&SMALL, captured)
            .map_err(io::Error::other)?;
        let image = ImageIdentity::parse(IMAGE).ok_or_else(|| io::Error::other("fixture image"))?;
        super::record(&candidate, &image, &campaign, &artifact).map_err(io::Error::other)?;
        let retained = read_with(&SMALL, &candidate, &artifact, IMAGE);
        for outcome in [started, retained] {
            let refusal = outcome.err().map(|error| error.to_string());
            let named = refusal.map(|text| text.contains("another scope than this tool"));
            assert_eq!(named, Some(true));
        }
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
fn a_campaign_that_cannot_be_kept_leaves_no_partial_copy() -> io::Result<()> {
    type Obstacle = fn(&Path, &Path) -> io::Result<()>;
    const OBSTACLES: [(&str, Obstacle); 2] = [
        ("recording", |staging, _| {
            fs::write(staging.join("native"), "")
        }),
        ("publication", |_, destination| fs::create_dir(destination)),
    ];
    for (failure, obstacle) in OBSTACLES {
        using(|captured, parent| {
            let artifact = parent.join("decisions");
            let outcome = produce_with(captured, IMAGE, &artifact, || {
                for entry in fs::read_dir(parent)? {
                    obstacle(&entry?.path(), &artifact)?;
                }
                Container::new(Fault::None).verify(&SMALL, captured)
            });
            assert!(outcome.is_err(), "{failure}");
            let mut kept = fs::read_dir(parent)?
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<io::Result<Vec<_>>>()?;
            kept.retain(|path| *path != artifact);
            assert_eq!(kept.len(), 0, "{failure}: {kept:?}");
            Ok(())
        })?;
    }
    Ok(())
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
