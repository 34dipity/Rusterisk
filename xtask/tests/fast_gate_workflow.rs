use std::{collections::BTreeSet, fs, io, path::Path, process::Command};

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

fn selected_features(selection: &str) -> io::Result<BTreeSet<String>> {
    const TREE: &str = "tree --locked --workspace --target x86_64-unknown-linux-gnu --prefix none --format {p}|{f}";
    let output = Command::new(env!("CARGO"))
        .args(TREE.split(' ').chain(selection.split(' ')))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("cargo tree"));
    }
    let packages = String::from_utf8(output.stdout).map_err(io::Error::other)?;
    Ok(packages
        .lines()
        .map(|package| package.trim_end_matches(" (*)").to_owned())
        .collect())
}

#[test]
fn the_product_tests_reuse_the_crates_of_the_workspace_build() -> io::Result<()> {
    const SOURCE_PARSER: [&str; 3] = ["proc-macro2", "quote", "syn"];
    let name = |package: &str| package.split(' ').next().map(str::to_owned);
    let built = selected_features("--edges normal,build")?;
    let tested = selected_features("--edges normal,build,dev --exclude xtask")?;
    let tested_names: BTreeSet<_> = tested.iter().filter_map(|package| name(package)).collect();
    let rebuilt: Vec<_> = built
        .difference(&tested)
        .filter_map(|package| name(package))
        .filter(|name| tested_names.contains(name) && !SOURCE_PARSER.contains(&name.as_str()))
        .collect();
    assert_eq!(rebuilt, Vec::<String>::new());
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
            "    cargo build --locked --workspace",
            "    target/debug/xtask hosted-check",
            "security target=\"target/xtask\":",
            "    cargo build --locked --target-dir {{ quote(target) }} --workspace --bin xtask",
            "    {{ quote(target) }}/debug/xtask security",
        ]
    );
    Ok(())
}
