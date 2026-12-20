use std::path::{Path, PathBuf};
use xtask::decision_mutation::{DecisionMutationError, Group, Scope, Unselected, SCOPE};

const ADDRESSES: Group = Group {
    label: "addresses",
    package: "rusterisk-sip",
    files: &["crates/sip/src/contact.rs"],
    tests: &["contact_limits"],
    shards: 2,
};
const SMALL: Scope = Scope {
    groups: &[ADDRESSES],
    unselected: &[Unselected {
        files: &["crates/sip/src/wake.rs"],
        reason: "The call tests observe the wake time.",
    }],
    equivalent: &[],
};

fn refused<T>(result: Result<T, DecisionMutationError>, reason: &str) {
    let text = result.err().map(|error| error.to_string());
    assert!(
        text.as_ref().is_some_and(|text| text.contains(reason)),
        "expected {reason:?}, received {text:?}"
    );
}

fn sources(root: &Path, directory: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(root.join(directory))? {
        let entry = entry?;
        let path = directory.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            sources(root, &path, found)?;
        } else {
            found.push(path);
        }
    }
    Ok(())
}

#[test]
fn every_settings_and_signaling_source_is_selected_or_has_a_reason() -> std::io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("workspace missing"))?;
    let mut found = Vec::new();
    for package in ["config", "sip"] {
        for directory in ["src", "tests"] {
            let directory = Path::new("crates").join(package).join(directory);
            sources(root, &directory, &mut found)?;
        }
    }
    SCOPE
        .check(found.iter().map(PathBuf::as_path))
        .map_err(std::io::Error::other)
}

#[test]
fn a_source_file_outside_the_scope_is_refused() {
    let known = [
        "crates/sip/src/contact.rs",
        "crates/sip/src/wake.rs",
        "crates/sip/src/contact/response_tests.rs",
        "crates/sip/tests/contact_limits.rs",
        "crates/media/src/lib.rs",
    ];
    let check = |files: &[&str]| SMALL.check(files.iter().map(Path::new));
    assert!(check(&known).is_ok());
    let added = [&known[..], &["crates/sip/src/contact/parking.rs"]].concat();
    refused(check(&added), "crates/sip/src/contact/parking.rs");
    refused(check(&known[1..]), "crates/sip/src/contact.rs");
    refused(check(&[known[0], known[3]]), "crates/sip/src/wake.rs");
    refused(check(&known[..3]), "contact_limits");
}

#[test]
fn a_source_file_has_one_place_in_the_scope() {
    const TWICE: Scope = Scope {
        groups: &[ADDRESSES, ADDRESSES],
        unselected: &[],
        equivalent: &[],
    };
    let files = [
        "crates/sip/src/contact.rs",
        "crates/sip/tests/contact_limits.rs",
    ];
    refused(
        TWICE.check(files.iter().map(Path::new)),
        "crates/sip/src/contact.rs",
    );
}
