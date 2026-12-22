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
    assert_eq!(recipes(&gate), ["hosted-check", "security"]);
    assert!(!gate.contains("RUST_TEST_THREADS"));
    Ok(())
}

#[test]
fn a_developer_can_run_each_check_of_the_fast_gate() -> io::Result<()> {
    let justfile = Path::new(env!("CARGO_MANIFEST_DIR")).join("../justfile");
    let justfile = fs::read_to_string(justfile)?;
    let gate = fast_gate()?;
    let mut missing = recipes(&gate);
    missing.retain(|recipe| !justfile.contains(&format!("\n{recipe}:\n")));
    assert_eq!(missing, [""; 0]);
    Ok(())
}
