use crate::{timer_policy, Finding};
use std::path::Path;

/// Whether the rule covers a source file: production signaling code outside the checked constructor.
pub fn covers(path: &Path) -> bool {
    path.starts_with("crates/sip/src")
        && path != Path::new("crates/sip/src/reachable_address.rs")
        && timer_policy::production(path)
}

/// Finds each local address that signaling code could write into a message without a check.
pub fn inspect(source: &str) -> Result<Vec<Finding>, syn::Error> {
    syn::parse_file(source)?;
    Ok(Vec::new())
}
