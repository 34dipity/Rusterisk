use std::{fs, io, path::Path};
use toml::Value;

fn development_setting(manifest: &str, path: &[&str]) -> io::Result<Option<Value>> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(manifest);
    let manifest: Value = toml::from_str(&fs::read_to_string(file)?).map_err(io::Error::other)?;
    Ok(["profile", "dev"]
        .iter()
        .chain(path)
        .try_fold(&manifest, |table, key| table.get(key))
        .cloned())
}

#[test]
fn development_builds_link_quickly_and_run_the_tooling_tests_quickly() -> io::Result<()> {
    for manifest in ["../Cargo.toml", "fuzz/Cargo.toml"] {
        assert_eq!(
            development_setting(manifest, &["debug"])?,
            Some("line-tables-only".into()),
            "{manifest}"
        );
    }
    for package in ["proc-macro2", "sha2", "syn@3"] {
        assert_eq!(
            development_setting("../Cargo.toml", &["package", package, "opt-level"])?,
            Some(3.into()),
            "{package}"
        );
    }
    Ok(())
}
