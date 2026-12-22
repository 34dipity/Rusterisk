use std::{fs, io, path::Path};

const LONGEST_GATE_MINUTES: u32 = 10;

fn fast_gate() -> io::Result<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows/check.yml");
    fs::read_to_string(path)?
        .split_once("    name: Fast gate\n")
        .map(|(_, gate)| gate.to_owned())
        .ok_or_else(|| io::Error::other("fast gate job"))
}

fn recipes(gate: &str) -> Vec<&str> {
    gate.lines()
        .filter_map(|line| line.trim().strip_prefix("- run: mise x -- just "))
        .collect()
}

#[test]
fn the_local_check_repeats_every_hosted_check() {
    let (local, hosted) = (xtask::local_checks(), xtask::hosted_checks());
    assert!(hosted.iter().all(|check| local.contains(&check.local())));
    assert_eq!(
        format!("{hosted:?}"),
        "[Complete(VendoredSources), Complete(Sources), BrowserPage, ProductTests]"
    );
    assert_eq!(
        format!("{local:?}"),
        "[VendoredSources, Sources, CoreMsrv, Node, Browser, Clippy, Types, Tests, FuzzClippy, FuzzTests]"
    );
}

#[test]
fn the_hosted_tests_leave_out_only_the_tooling() {
    assert_eq!(
        xtask::hosted_tests(),
        ["test", "--workspace", "--locked", "--exclude", "xtask"]
    );
}

#[test]
fn the_fast_gate_repeats_only_the_light_checks_within_ten_minutes() -> io::Result<()> {
    let gate = fast_gate()?;
    let minutes = gate
        .lines()
        .find_map(|line| line.trim().strip_prefix("timeout-minutes: "))
        .ok_or_else(|| io::Error::other("fast gate timeout"))?
        .parse::<u32>()
        .map_err(io::Error::other)?;
    assert!(minutes <= LONGEST_GATE_MINUTES, "{minutes}");
    assert_eq!(recipes(&gate), ["hosted-check", "security target"]);
    assert!(!gate.contains("RUST_TEST_THREADS"));
    Ok(())
}

#[test]
fn the_fast_gate_builds_small_programs_and_caches_them_for_the_current_profiles() -> io::Result<()>
{
    let gate = fast_gate()?;
    let settings: Vec<_> = gate
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("CARGO_") || line.starts_with("key:"))
        .collect();
    assert_eq!(
        settings,
        [
            "CARGO_PROFILE_DEV_DEBUG: \"0\"",
            "key: ${{ hashFiles('Cargo.toml') }}"
        ]
    );
    Ok(())
}

#[test]
fn the_hosted_recipe_compiles_the_shared_dependencies_once() -> io::Result<()> {
    let justfile = Path::new(env!("CARGO_MANIFEST_DIR")).join("../justfile");
    let justfile = fs::read_to_string(justfile)?;
    let recipe = |name: &str| -> Vec<_> {
        justfile
            .lines()
            .skip_while(|line| !line.starts_with(name))
            .take_while(|line| !line.is_empty())
            .collect()
    };
    assert_eq!(
        [recipe("hosted-check"), recipe("security")].concat(),
        [
            "hosted-check:",
            "    cargo run --locked --package xtask -- hosted-check",
            "security target=\"target/xtask\":",
            "    cargo run --locked --target-dir {{ quote(target) }} --package xtask -- security",
        ]
    );
    Ok(())
}
