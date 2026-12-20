//! Changes settings and address decisions and requires a failing test for each.

use crate::process::ProcessError;

mod completed;
mod outcomes;
mod plan;
mod runner;
mod scope;
pub use completed::CompletedCampaign;
pub use outcomes::{Campaign, Inventory};
pub use plan::{Phase, Plan, Step};
pub use runner::execute;
#[cfg(test)]
pub(crate) use runner::fixture;
#[cfg(unix)]
pub(crate) use runner::{follow, verify};
pub use scope::{Equivalent, Group, Scope, Unselected, SCOPE};

#[derive(Debug)]
pub enum DecisionMutationError {
    Plan,
    Scope(String),
    Inventory(String),
    Results(String),
    Source(String),
    Io(std::io::Error),
    Json(serde_json::Error),
    Process(ProcessError),
    Phase {
        label: String,
        source: ProcessError,
    },
    FollowUp {
        operation: String,
        context: &'static str,
        follow_up: String,
    },
}

impl std::fmt::Display for DecisionMutationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plan => formatter.write_str("invalid bounded decision mutation plan"),
            Self::Scope(reason) => write!(formatter, "decision mutation scope: {reason}"),
            Self::Inventory(reason) => write!(formatter, "decision mutation list: {reason}"),
            Self::Results(reason) => write!(formatter, "decision mutation result: {reason}"),
            Self::Source(reason) => write!(formatter, "decision mutation source: {reason}"),
            Self::Io(error) => error.fmt(formatter),
            Self::Json(error) => error.fmt(formatter),
            Self::Process(error) => error.fmt(formatter),
            Self::Phase { label, source } => {
                write!(formatter, "decision mutation phase {label}: {source}")
            }
            Self::FollowUp {
                operation,
                context,
                follow_up,
            } => write!(formatter, "{operation}; {context}: {follow_up}"),
        }
    }
}

impl std::error::Error for DecisionMutationError {}

impl From<std::io::Error> for DecisionMutationError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
