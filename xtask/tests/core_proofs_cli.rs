use std::process::Command;

#[test]
fn proof_dry_runs_require_an_immutable_image_and_never_contact_the_daemon(
) -> Result<(), std::io::Error> {
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("workspace missing"))?;
    let image = "registry.example/core-proofs@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["core-proofs", "--dry-run", "--image", image])
        .env("PATH", "")
        .current_dir(project)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let runs: Vec<_> = stdout
        .lines()
        .filter(|line| line.contains("docker run "))
        .collect();
    assert_eq!(runs.len(), 4);
    for (run, suite) in runs.iter().zip(xtask::core_proofs::ProofSuite::ALL) {
        assert!(run.starts_with("maximum budget=510s "));
        let solver = if suite.directory() == "slots" {
            "minisat"
        } else {
            "kissat"
        };
        let workers = if matches!(suite.directory(), "ownership" | "phone") {
            2
        } else {
            1
        };
        assert_eq!(run.matches("--jobs=").count(), 1);
        assert!(run.contains(&format!(" --jobs={workers} ")));
        assert_eq!(run.matches("--solver=").count(), 1);
        assert!(run.contains(&format!(" --solver={solver} ")));
        assert!(run.contains(&format!("/results/{},target=/results", suite.directory())));
        assert_eq!(run.matches("--harness ").count(), suite.harnesses().len());
        for name in suite.harnesses() {
            assert!(run.contains(&format!("--harness {name}")));
        }
    }
    let count = format!("{} harnesses", xtask::core_proofs::HARNESSES.len());
    for expected in [
        "Kani 0.68.0",
        "total budget=900s",
        "limited by remaining whole seconds",
        "--cpus=2",
        "--memory=2g",
        "--network=none",
        count.as_str(),
        image,
        "docker rm --force",
    ] {
        assert!(stdout.contains(expected), "{expected}");
    }
    for arguments in [
        ["core-proofs", "--run", "--image", "latest"],
        ["core-proofs", "--dry-run", "--image", "latest"],
    ] {
        let rejected = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(arguments)
            .env("PATH", "")
            .current_dir(project)
            .output()?;
        assert!(!rejected.status.success());
    }
    let rejected = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["core-proofs", "--dry-run", "--image", image, "--run"])
        .env("PATH", "")
        .current_dir(project)
        .output()?;
    assert!(!rejected.status.success());
    Ok(())
}
