use std::process::Command;
use xtask::{core_miri::CapturedCoreMiri, core_mutation::CapturedCoreMutation};

const IMAGE: &str = "registry.example/core-assurance@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn assurance_dry_runs_bind_actual_tests_and_require_no_daemon() -> Result<(), std::io::Error> {
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("workspace missing"))?;
    let miri = CapturedCoreMiri::read(project).map_err(std::io::Error::other)?;
    let mutation = CapturedCoreMutation::read(project).map_err(std::io::Error::other)?;
    for (task, targets, tests) in [
        ("core-miri", miri.targets().len(), miri.tests().len()),
        (
            "core-mutation",
            mutation.targets().len(),
            mutation.tests().len(),
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args([task, "--dry-run", "--image", IMAGE])
            .current_dir(project)
            .env("PATH", "")
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        for expected in [
            format!("{targets} integration targets"),
            format!("{tests} tests"),
        ] {
            assert!(stdout.contains(&expected), "{expected}");
        }
        for expected in [
            "--cpus=2",
            "--memory=2g",
            "budget=900s",
            "docker rm --force",
            IMAGE,
        ] {
            assert!(stdout.contains(expected), "{expected}");
        }
        let cleanup = "docker rm --force --volumes ";
        assert_eq!(
            stdout.matches(cleanup).count(),
            usize::from(task == "core-mutation")
        );
        if task == "core-mutation" {
            assert!(stdout
                .lines()
                .any(|line| line.contains(cleanup) && line.ends_with("-mutations")));
            assert_eq!(stdout.matches("type=volume,target=/var/tmp").count(), 1);
            let run = stdout
                .lines()
                .find(|line| line.starts_with("phase=mutations "))
                .ok_or_else(|| std::io::Error::other("Missing mutation phase"))?;
            assert!(run.contains("--mount type=volume,target=/var/tmp "));
            assert!(run.contains("--env=CARGO_TARGET_DIR=/var/tmp/target "));
            assert!(run.contains("--env=TMPDIR=/var/tmp "));
            for expected in [
                "2 source-bound field mutations",
                "terminal-state-build",
                "connection-claim-tests",
                "budget=60s",
            ] {
                assert!(stdout.contains(expected), "{expected}");
            }
        }
        let rejected = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args([task, "--dry-run", "--image", "latest"])
            .current_dir(project)
            .env("PATH", "")
            .output()?;
        assert!(!rejected.status.success());
    }
    Ok(())
}

/// The `docker` command of this test prints its arguments.
#[cfg(unix)]
#[test]
fn a_started_phase_runs_as_the_owner_of_its_results() -> Result<(), std::io::Error> {
    use std::os::unix::fs::MetadataExt;
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("workspace missing"))?;
    let directory =
        std::env::temp_dir().join(format!("rusterisk-assurance-user-{}", std::process::id()));
    std::fs::create_dir(&directory)?;
    std::os::unix::fs::symlink("/bin/echo", directory.join("docker"))?;
    let owner = std::fs::metadata(&directory)?;
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["core-miri", "--run", "--image", IMAGE])
        .current_dir(project)
        .env("PATH", &directory)
        .env("TMPDIR", &directory)
        .output()?;
    std::fs::remove_file(directory.join("docker"))?;
    std::fs::remove_dir(&directory)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let started = stdout
        .lines()
        .find(|line| line.starts_with("run "))
        .ok_or_else(|| std::io::Error::other("Missing started phase"))?;
    assert_eq!(
        started.split(' ').nth(1),
        Some(format!("--user={}:{}", owner.uid(), owner.gid()).as_str())
    );
    Ok(())
}

#[test]
fn startup_failure_removes_all_owned_source_and_result_files() -> Result<(), std::io::Error> {
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("workspace missing"))?;
    let directory =
        std::env::temp_dir().join(format!("rusterisk-assurance-cli-{}", std::process::id()));
    std::fs::create_dir(&directory)?;
    let operation = (|| {
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(["core-miri", "--run", "--image", IMAGE])
            .current_dir(project)
            .env("PATH", "")
            .env("TMPDIR", &directory)
            .env("TMP", &directory)
            .env("TEMP", &directory)
            .output()?;
        if output.status.success()
            || !String::from_utf8_lossy(&output.stdout).contains("phase=miri-setup")
            || !String::from_utf8_lossy(&output.stderr).contains("assurance cleanup failed")
        {
            return Err(std::io::Error::other(
                "startup failure did not reach the Miri setup phase",
            ));
        }
        if std::fs::read_dir(&directory)?.next().is_some() {
            return Err(std::io::Error::other("startup failure leaked owned files"));
        }
        Ok(())
    })();
    let cleanup = std::fs::remove_dir(&directory);
    operation.and(cleanup)
}
