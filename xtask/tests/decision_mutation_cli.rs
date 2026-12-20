use std::process::{Command, Output};
use xtask::decision_mutation::{Phase, SCOPE};

const IMAGE: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn preview(arguments: &[&str]) -> std::io::Result<Output> {
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("workspace missing"))?;
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("decision-mutation")
        .args(arguments)
        .current_dir(project)
        .env("PATH", "")
        .output()
}

#[test]
fn a_preview_shows_every_bounded_part_without_a_daemon() -> std::io::Result<()> {
    let output = preview(&["--dry-run", "--image", IMAGE])?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let phases = Phase::all(&SCOPE);
    for phase in &phases {
        let prefix = format!("phase={} budget=900s docker run --rm ", phase.label());
        let line = stdout
            .lines()
            .find(|line| line.starts_with(&prefix))
            .ok_or_else(|| std::io::Error::other(format!("missing {prefix}")))?;
        for expected in [
            "--cpus=2",
            "--memory=2g",
            "--memory-swap=2g",
            "--pids-limit=256",
            "--cap-drop=ALL",
            "--read-only",
            "target=/project,readonly",
            " 880s cargo ",
            IMAGE,
        ] {
            assert!(line.contains(expected), "{expected}: {line}");
        }
        let network = if matches!(phase, Phase::Fetch) {
            "--network=bridge"
        } else {
            "--network=none"
        };
        assert!(line.contains(network), "{line}");
    }
    let cleanup = "interruption cleanup: budget=30s docker rm --force --volumes ";
    assert_eq!(stdout.matches(cleanup).count(), phases.len());
    for group in SCOPE.groups {
        for part in 0..group.shards {
            let shard = format!("--shard={part}/{} ", group.shards);
            assert!(stdout.lines().any(|line| line.contains(&shard)
                && line.contains("--baseline=run")
                && line.contains(&format!("--package {} ", group.package))));
        }
        for file in group.files {
            assert!(stdout.contains(&format!("--file {file} ")), "{file}");
        }
        for test in group.tests {
            assert!(stdout.contains(&format!("--test {test}")), "{test}");
        }
    }
    Ok(())
}

#[test]
fn a_campaign_needs_a_mode_and_an_immutable_image() -> std::io::Result<()> {
    for arguments in [
        &["--dry-run", "--image", "latest"][..],
        &["--image", IMAGE],
        &["--check", "--image", IMAGE],
    ] {
        assert!(!preview(arguments)?.status.success(), "{arguments:?}");
    }
    Ok(())
}
