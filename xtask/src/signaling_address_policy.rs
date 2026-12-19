use crate::timer_policy;
use std::path::Path;

/// Whether the rule covers a source file: production signaling code outside the checked constructor.
pub fn covers(path: &Path) -> bool {
    path.starts_with("crates/sip/src")
        && path != Path::new("crates/sip/src/reachable_address.rs")
        && timer_policy::production(path)
}
