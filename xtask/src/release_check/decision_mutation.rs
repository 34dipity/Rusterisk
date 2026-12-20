use super::CapturedReleaseSource;
use crate::{decision_mutation::DecisionMutationError, reference::ImageIdentity};
use std::path::Path;

#[cfg(unix)]
mod artifacts;

/// A complete decision campaign on one captured source in one image.
pub struct DecisionMutationOutcome<'source> {
    captured: &'source CapturedReleaseSource,
    image: ImageIdentity,
}

impl DecisionMutationOutcome<'_> {
    pub fn inputs(&self) -> impl Iterator<Item = (&Path, &[u8])> {
        self.captured.files()
    }

    pub fn image(&self) -> &str {
        self.image.as_str()
    }
}

impl CapturedReleaseSource {
    /// Runs the complete campaign and publishes its reports with the checked source.
    pub fn verify_decision_mutation_artifact(
        &self,
        image: &str,
        destination: &Path,
    ) -> Result<DecisionMutationOutcome<'_>, DecisionMutationError> {
        #[cfg(unix)]
        {
            artifacts::produce(self, image, destination)
        }
        #[cfg(not(unix))]
        {
            let _ = (image, destination);
            Err(DecisionMutationError::Process(
                crate::process::ProcessError::UnsupportedSupervision,
            ))
        }
    }

    /// Judges the retained reports again for the same source and image.
    pub fn read_decision_mutation_artifact(
        &self,
        directory: &Path,
        image: &str,
    ) -> Result<DecisionMutationOutcome<'_>, DecisionMutationError> {
        #[cfg(unix)]
        {
            artifacts::read(self, directory, image)
        }
        #[cfg(not(unix))]
        {
            let _ = (directory, image);
            Err(DecisionMutationError::Process(
                crate::process::ProcessError::UnsupportedSupervision,
            ))
        }
    }
}
