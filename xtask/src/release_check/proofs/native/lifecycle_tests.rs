//! Exercises retained lifecycle decisions with the private proof model.

use super::{execute_with, prepare, ProofPort};
use crate::{
    core_proofs::{
        artifact_fixture::{using_fixture, Fixture, IMAGE},
        CapturedCoreProofs, ProofError, ProofSuite, HARNESSES,
    },
    process::ProcessError,
    release_check::{CapturedReleaseSource, SourceInputs},
};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    process::Command,
    time::Duration,
};

#[derive(Clone, Copy)]
enum AtFinish {
    Preserve,
    Reject,
    ChangeProjection,
    ChangeRelease,
}

#[derive(Default)]
struct Observed {
    finishes: usize,
    native: Vec<(ProofSuite, Vec<u8>)>,
}

struct Port<'a> {
    fixture: &'a mut Fixture,
    destination: &'a Path,
    observed: &'a mut Observed,
    at_finish: AtFinish,
}

fn require(valid: bool, reason: &'static str) -> io::Result<()> {
    if valid {
        Ok(())
    } else {
        Err(io::Error::other(reason))
    }
}

fn change(path: &Path) -> Result<(), ProcessError> {
    let mut file = fs::OpenOptions::new().append(true).open(path)?;
    file.write_all(b"\n")?;
    file.flush()?;
    Ok(())
}

impl ProofPort for Port<'_> {
    fn run(&mut self, command: &mut Command, budget: Duration) -> Result<(), ProcessError> {
        self.fixture.perform_work(command, budget)
    }

    fn run_cleanup(&mut self, command: &mut Command, budget: Duration) -> Result<(), ProcessError> {
        self.fixture.perform_cleanup(command, budget)
    }

    fn finish(self) -> Result<(), ProcessError> {
        self.observed.finishes += 1;
        require(
            !self.destination.try_exists()?,
            "Modeled proofs published before supervisor finish",
        )?;
        let working = self.fixture.working()?;
        for suite in ProofSuite::ALL {
            let native = fs::read(
                working
                    .join("results")
                    .join(suite.directory())
                    .join("kani.json"),
            )?;
            suite.validate(&native).map_err(io::Error::other)?;
            self.observed.native.push((suite, native));
        }
        match self.at_finish {
            AtFinish::Preserve => Ok(()),
            AtFinish::Reject => Err(ProcessError::InvalidOutput),
            AtFinish::ChangeProjection => change(&working.join("source/crates/core/src/lib.rs")),
            AtFinish::ChangeRelease => {
                change(&working.join("release-source/xtask/src/core_proofs.rs"))
            }
        }
    }
}

fn release_source() -> io::Result<CapturedReleaseSource> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| io::Error::other("Proof model project directory is missing"))?;
    let captured = CapturedReleaseSource::read(root).map_err(io::Error::other)?;
    let core = CapturedCoreProofs::read(root).map_err(io::Error::other)?;
    let inputs = SourceInputs::new(core.inputs()).map_err(io::Error::other)?;
    captured
        .inputs()
        .and_then(|release| release.bind(&inputs))
        .map_err(io::Error::other)?;
    Ok(captured)
}

fn cleaned(fixture: &Fixture, observed: &Observed) -> io::Result<()> {
    require(
        fixture.runs == 5 && fixture.cleanups == 0 && observed.finishes == 1,
        "Proof model did not complete all five suites before finishing",
    )?;
    require(
        observed.native.len() == 5,
        "A native proof suite is missing",
    )?;
    for (suite, bytes) in &observed.native {
        suite.validate(bytes).map_err(io::Error::other)?;
    }
    require(
        !fixture.working()?.try_exists()?,
        "Retained proof execution left its owned working directory",
    )?;
    for entry in fs::read_dir(&fixture.root)? {
        let entry = entry?;
        let name = entry.file_name();
        let text = name
            .to_str()
            .ok_or_else(|| io::Error::other("Proof model entry is not UTF-8"))?;
        require(
            !text.starts_with("proof-artifacts-"),
            "Retained proof publication left a staging directory",
        )?;
    }
    Ok(())
}

#[test]
fn modeled_retained_proofs_publish_after_finish_and_preserve_native_bytes() -> io::Result<()> {
    using_fixture(|fixture| {
        let captured = release_source()?;
        let destination = fixture.root.join("published");
        let prepared = prepare(&captured, IMAGE, &destination).map_err(io::Error::other)?;
        let mut observed = Observed::default();
        let outcome = execute_with(
            prepared,
            Port {
                fixture,
                destination: &destination,
                observed: &mut observed,
                at_finish: AtFinish::Preserve,
            },
        )
        .map_err(io::Error::other)?;
        cleaned(fixture, &observed)?;
        require(
            outcome.image() == IMAGE && outcome.harnesses() == HARNESSES,
            "Modeled proof outcome lost its image or declared harnesses",
        )?;
        let metadata: toml::Value =
            toml::from_str(&fs::read_to_string(destination.join("native-check.toml"))?)
                .map_err(io::Error::other)?;
        let solvers = metadata
            .get("solvers")
            .and_then(toml::Value::as_table)
            .ok_or_else(|| io::Error::other("Retained proof metadata omitted the suite solvers"))?;
        let workers = metadata
            .get("workers")
            .and_then(toml::Value::as_table)
            .ok_or_else(|| io::Error::other("Retained proof metadata omitted the worker counts"))?;
        require(
            workers.len() == observed.native.len()
                && workers.get("ownership").and_then(toml::Value::as_integer) == Some(2)
                && workers.get("phone").and_then(toml::Value::as_integer) == Some(2)
                && workers.get("tones").and_then(toml::Value::as_integer) == Some(1)
                && workers.get("slots").and_then(toml::Value::as_integer) == Some(1)
                && workers.get("media").and_then(toml::Value::as_integer) == Some(1),
            "Retained proof worker counts differ from the verification plan",
        )?;
        require(
            metadata.get("format").and_then(toml::Value::as_integer) == Some(5)
                && solvers.len() == observed.native.len()
                && solvers.get("slots").and_then(toml::Value::as_str) == Some("minisat")
                && metadata.get("scratch_mount").and_then(toml::Value::as_str)
                    == Some("type=volume,target=/tmp,volume-nocopy"),
            "Retained proof metadata omitted its solver or scratch boundary",
        )?;
        let expected = SourceInputs::new(outcome.inputs())
            .map_err(io::Error::other)?
            .key();
        for (suite, bytes) in &observed.native {
            let native: serde_json::Value =
                serde_json::from_slice(bytes).map_err(io::Error::other)?;
            let solver = native["tools"]["solvers"][0]["name"]
                .as_str()
                .ok_or_else(|| io::Error::other("Missing native solver"))?;
            require(
                solvers.get(suite.directory()).and_then(toml::Value::as_str) == Some(solver),
                "Retained solver assignment differs from the native result",
            )?;
            let path = destination
                .join("native/results")
                .join(suite.directory())
                .join("kani.json");
            require(
                fs::read(&path)? == *bytes,
                "Retained proof publication changed its native JSON bytes",
            )?;
            fs::remove_file(&path)?;
            require(
                captured
                    .read_core_proofs_artifact(&destination, IMAGE)
                    .is_err(),
                "Retained proof reader accepted an incomplete set of native reports",
            )?;
            fs::write(path, bytes)?;
        }
        captured
            .check(&destination.join("native/release-source"))
            .map_err(io::Error::other)?;
        let retained = captured
            .read_core_proofs_artifact(&destination, IMAGE)
            .map_err(io::Error::other)?;
        require(
            SourceInputs::new(retained.inputs())
                .map_err(io::Error::other)?
                .key()
                == expected
                && retained.image() == IMAGE
                && retained.harnesses() == HARNESSES,
            "Modeled proof reader changed the retained source, image, or harnesses",
        )?;
        reject_incompatible_profiles(&captured, &destination, &metadata, solvers)?;
        Ok(())
    })
}

fn reject_incompatible_profiles(
    captured: &CapturedReleaseSource,
    destination: &Path,
    metadata: &toml::Value,
    solvers: &toml::Table,
) -> io::Result<()> {
    let metadata_path = destination.join("native-check.toml");
    let original = fs::read(&metadata_path)?;
    let mut sequential = metadata.clone();
    sequential
        .as_table_mut()
        .and_then(|table| table.remove("workers"))
        .ok_or_else(|| io::Error::other("Missing worker counts"))?;
    sequential["format"] = 4.into();
    let mut legacy = sequential.clone();
    legacy["format"] = 3.into();
    let table = legacy
        .as_table_mut()
        .ok_or_else(|| io::Error::other("Missing metadata"))?;
    table
        .remove("solvers")
        .ok_or_else(|| io::Error::other("Missing solvers"))?;
    table.insert("solver".into(), "kissat".into());
    let check_rejection = |profile: &toml::Value| {
        fs::write(
            &metadata_path,
            toml::to_string(profile).map_err(io::Error::other)?,
        )?;
        require(
            captured
                .read_core_proofs_artifact(destination, IMAGE)
                .is_err(),
            "Retained proof reader accepted a different execution profile",
        )
    };
    check_rejection(&legacy)?;
    check_rejection(&sequential)?;
    sequential["format"] = 5.into();
    check_rejection(&sequential)?;
    for suite in ["ownership", "tones", "slots", "media", "phone"] {
        let mut rescheduled = metadata.clone();
        rescheduled["workers"][suite] = if matches!(suite, "ownership" | "phone") {
            1.into()
        } else {
            2.into()
        };
        check_rejection(&rescheduled)?;
        let mut changed = metadata.clone();
        changed["solvers"][suite] = if solvers[suite].as_str() == Some("minisat") {
            "kissat".into()
        } else {
            "minisat".into()
        };
        check_rejection(&changed)?;
    }
    let mut previous = metadata.clone();
    previous["solvers"]["slots"] = "cadical".into();
    check_rejection(&previous)?;
    for value in [
        "type=tmpfs,target=/tmp",
        "type=bind,source=/foreign,target=/tmp",
    ] {
        let mut changed = metadata.clone();
        changed["scratch_mount"] = value.into();
        check_rejection(&changed)?;
    }
    fs::write(metadata_path, original)
}

#[test]
fn modeled_finish_failure_prevents_artifact_publication() -> io::Result<()> {
    using_fixture(|fixture| {
        let captured = release_source()?;
        let destination = fixture.root.join("published");
        let prepared = prepare(&captured, IMAGE, &destination).map_err(io::Error::other)?;
        let mut observed = Observed::default();
        let error = execute_with(
            prepared,
            Port {
                fixture,
                destination: &destination,
                observed: &mut observed,
                at_finish: AtFinish::Reject,
            },
        )
        .err()
        .ok_or_else(|| io::Error::other("Failed model finish produced an outcome"))?;
        cleaned(fixture, &observed)?;
        require(
            !destination.try_exists()?
                && error
                    .to_string()
                    .contains(&ProcessError::InvalidOutput.to_string()),
            "Failed model finish published an artifact or lost its primary error",
        )
    })
}

#[test]
fn modeled_source_changes_at_finish_prevent_artifact_publication() -> io::Result<()> {
    for at_finish in [AtFinish::ChangeProjection, AtFinish::ChangeRelease] {
        using_fixture(|fixture| {
            let captured = release_source()?;
            let destination = fixture.root.join("published");
            let prepared = prepare(&captured, IMAGE, &destination).map_err(io::Error::other)?;
            let mut observed = Observed::default();
            let error = execute_with(
                prepared,
                Port {
                    fixture,
                    destination: &destination,
                    observed: &mut observed,
                    at_finish,
                },
            )
            .err()
            .ok_or_else(|| io::Error::other("Changed model source produced an outcome"))?;
            cleaned(fixture, &observed)?;
            require(
                !destination.try_exists()?
                    && error
                        .to_string()
                        .contains(&ProofError::SourceChanged.to_string()),
                "Changed model source published an artifact or lost its source rejection",
            )
        })?;
    }
    Ok(())
}
