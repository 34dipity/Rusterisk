use super::{CapturedReleaseSource, DecisionMutationOutcome};
use crate::{
    decision_mutation::{follow, verify, CompletedCampaign, DecisionMutationError, Scope, SCOPE},
    reference::ImageIdentity,
    release_check::native_artifacts::{
        fingerprints, read_regular, FileFingerprint, NativeArtifactPublication,
    },
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::Path};

const METADATA: &str = "native-check.toml";
const KIND: &str = "decision-mutation";
const SOURCE: &str = "native/release-source";
const REPORTS: &str = "native/reports";
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    format: u32,
    kind: String,
    image: String,
    files: Vec<FileFingerprint>,
}

fn source_error(error: impl std::fmt::Display) -> DecisionMutationError {
    DecisionMutationError::Source(error.to_string())
}

fn record(
    captured: &CapturedReleaseSource,
    image: &ImageIdentity,
    campaign: &CompletedCampaign,
    root: &Path,
) -> Result<(), DecisionMutationError> {
    fs::create_dir_all(root.join(REPORTS))?;
    captured
        .write(&root.join(SOURCE), &root.join("native/captured-browser"))
        .map_err(source_error)?;
    for (label, report) in campaign.reports() {
        fs::write(root.join(REPORTS).join(format!("{label}.json")), report)?;
    }
    list(root, image)
}

/// Names each retained file and its content.
fn list(root: &Path, image: &ImageIdentity) -> Result<(), DecisionMutationError> {
    let metadata = Metadata {
        format: 1,
        kind: KIND.to_owned(),
        image: image.as_str().to_owned(),
        files: fingerprints(root)?,
    };
    fs::write(
        root.join(METADATA),
        toml::to_string(&metadata).map_err(io::Error::other)?,
    )?;
    Ok(())
}

fn produce_with<'source>(
    captured: &'source CapturedReleaseSource,
    image: &str,
    destination: &Path,
    campaign: impl FnOnce() -> Result<CompletedCampaign, DecisionMutationError>,
) -> Result<DecisionMutationOutcome<'source>, DecisionMutationError> {
    let image = ImageIdentity::parse(image).ok_or(DecisionMutationError::Plan)?;
    Scope::check_tool(captured.files())?;
    let publication = NativeArtifactPublication::reserve(destination, KIND)?;
    let staging = publication.staging().to_owned();
    let published = campaign().and_then(|campaign| {
        record(captured, &image, &campaign, &staging)?;
        publication.publish_completed(Ok(()))?;
        Ok(())
    });
    published.or_else(|error| {
        follow(
            Err(error),
            fs::remove_dir_all(&staging).map_err(DecisionMutationError::Io),
            "decision mutation staging cleanup failed",
        )
    })?;
    Ok(DecisionMutationOutcome { captured, image })
}

pub(super) fn produce<'source>(
    captured: &'source CapturedReleaseSource,
    image: &str,
    destination: &Path,
) -> Result<DecisionMutationOutcome<'source>, DecisionMutationError> {
    produce_with(captured, image, destination, || verify(captured, image))
}

fn read_with<'source>(
    scope: &Scope,
    captured: &'source CapturedReleaseSource,
    directory: &Path,
    image: &str,
) -> Result<DecisionMutationOutcome<'source>, DecisionMutationError> {
    let image = ImageIdentity::parse(image).ok_or(DecisionMutationError::Plan)?;
    let refuse = |reason: &str| Err(DecisionMutationError::Results(reason.to_owned()));
    let mut retained = fingerprints(directory)?;
    retained.retain(|file| file.path() != METADATA);
    let metadata = read_regular(&directory.join(METADATA), MAX_BYTES)?;
    let metadata: Metadata =
        toml::from_str(std::str::from_utf8(&metadata).map_err(io::Error::other)?)
            .map_err(io::Error::other)?;
    if metadata.format != 1 || metadata.kind != KIND || metadata.image != image.as_str() {
        return refuse("the artifact has another format, check, or image");
    }
    if metadata.files != retained {
        return refuse("the retained files changed");
    }
    captured
        .check(&directory.join(SOURCE))
        .map_err(source_error)?;
    let mut reports = BTreeMap::new();
    for file in &retained {
        let Ok(name) = Path::new(file.path()).strip_prefix(REPORTS) else {
            continue;
        };
        let label = name.to_str().and_then(|name| name.strip_suffix(".json"));
        let Some(label) = label else {
            return refuse(&format!("{}: not a report", file.path()));
        };
        let report = read_regular(&directory.join(file.path()), MAX_BYTES)?;
        reports.insert(label.to_owned(), report);
    }
    Scope::check_tool(captured.files())?;
    scope.check(captured.files().map(|(path, _)| path))?;
    CompletedCampaign::judge(scope, reports)?;
    Ok(DecisionMutationOutcome { captured, image })
}

pub(super) fn read<'source>(
    captured: &'source CapturedReleaseSource,
    directory: &Path,
    image: &str,
) -> Result<DecisionMutationOutcome<'source>, DecisionMutationError> {
    read_with(&SCOPE, captured, directory, image)
}

#[cfg(test)]
mod tests;
