use super::{CapturedReleaseSource, DecisionMutationOutcome};
use crate::{
    decision_mutation::{follow, verify, CompletedCampaign, DecisionMutationError},
    reference::ImageIdentity,
    release_check::native_artifacts::{fingerprints, FileFingerprint, NativeArtifactPublication},
};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

const METADATA: &str = "native-check.toml";
const KIND: &str = "decision-mutation";
const SOURCE: &str = "native/release-source";
const REPORTS: &str = "native/reports";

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
    let publication = NativeArtifactPublication::reserve(destination, KIND)?;
    let campaign = campaign().or_else(|error| {
        follow(
            Err(error),
            fs::remove_dir(publication.staging()).map_err(DecisionMutationError::Io),
            "decision mutation staging cleanup failed",
        )
    })?;
    record(captured, &image, &campaign, publication.staging())?;
    publication.publish_completed(Ok(()))?;
    Ok(DecisionMutationOutcome { captured, image })
}

pub(super) fn produce<'source>(
    captured: &'source CapturedReleaseSource,
    image: &str,
    destination: &Path,
) -> Result<DecisionMutationOutcome<'source>, DecisionMutationError> {
    produce_with(captured, image, destination, || verify(captured, image))
}

#[cfg(test)]
mod tests;
