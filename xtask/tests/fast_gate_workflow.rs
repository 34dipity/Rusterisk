use std::{fs, io, path::Path};

const SLOWEST_COLD_GATE_MINUTES: u32 = 25;
const MARGIN_MINUTES: u32 = 15;

#[test]
fn the_fast_gate_outlasts_its_slowest_cold_build_by_fifteen_minutes() -> io::Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows/check.yml");
    let workflow = fs::read_to_string(path)?;
    let (_, gate) = workflow
        .split_once("    name: Fast gate\n")
        .ok_or_else(|| io::Error::other("fast gate job"))?;
    let minutes = gate
        .lines()
        .find_map(|line| line.trim().strip_prefix("timeout-minutes: "))
        .ok_or_else(|| io::Error::other("fast gate timeout"))?
        .parse::<u32>()
        .map_err(io::Error::other)?;
    assert!(minutes >= SLOWEST_COLD_GATE_MINUTES + MARGIN_MINUTES);
    Ok(())
}
