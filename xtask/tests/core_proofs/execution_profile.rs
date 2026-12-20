use super::{complete, CoreProofPlan, ProofError, HARNESSES, IMAGE};

#[test]
fn settings_references_and_candidates_stay_in_the_ownership_report() {
    let names = HARNESSES
        .into_iter()
        .filter(|name| name.starts_with("proofs::settings_"))
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 4);
    for name in names {
        assert!(
            super::ProofSuite::Ownership.harnesses().contains(&name),
            "{name}"
        );
    }
}

#[test]
fn full_tone_commands_run_alone_with_their_schedule_and_counter() -> Result<(), ProofError> {
    let tones = super::ProofSuite::ALL
        .into_iter()
        .find(|suite| suite.directory() == "tones")
        .ok_or(ProofError::Plan)?;
    let expected = [
        "proofs::digit_sequences_change_only_at_their_wake",
        "proofs::digits::admission_requires_every_key_in_a_full_command",
        "proofs::digits::every_key_position_obeys_the_send_deadline_and_final_pause",
        "proofs::digits::a_drained_outbox_issues_each_token_once_until_exhaustion",
    ];
    assert_eq!(tones.harnesses(), expected);
    Ok(())
}

#[test]
fn call_settings_and_tone_slots_share_one_report() -> Result<(), ProofError> {
    let slots = super::ProofSuite::ALL
        .into_iter()
        .find(|suite| suite.directory() == "slots")
        .ok_or(ProofError::Plan)?;
    let names = HARNESSES
        .into_iter()
        .filter(|name| {
            name.starts_with("proofs::slots::")
                || name.starts_with("proofs::settings::")
                || *name == "proofs::digits::stale_tone_completions_never_free_a_reused_slot"
        })
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 15);
    assert_eq!(
        names
            .iter()
            .filter(|n| n.starts_with("proofs::settings::"))
            .count(),
        5
    );
    assert_eq!(slots.harnesses(), names);
    Ok(())
}

#[test]
fn all_media_task_harnesses_share_an_isolated_report() -> Result<(), ProofError> {
    let media = super::ProofSuite::ALL
        .into_iter()
        .find(|suite| suite.directory() == "media")
        .ok_or(ProofError::Plan)?;
    let names = HARNESSES
        .into_iter()
        .filter(|name| name.starts_with("proofs::media::"))
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 7);
    assert_eq!(media.harnesses(), names);
    Ok(())
}

#[test]
fn the_proof_suites_share_the_time_budget_and_isolate_their_outputs() -> Result<(), ProofError> {
    use xtask::core_proofs::ProofSuite;
    let plan = CoreProofPlan::new("fixture", "/project/core", "/project/results", IMAGE)?;
    let mut selected = Vec::new();
    let directories = ["ownership", "tones", "slots", "media", "phone"];
    assert_eq!(
        ProofSuite::ALL.map(ProofSuite::directory).as_slice(),
        directories
    );
    for (suite, name) in ProofSuite::ALL.into_iter().zip(directories) {
        let step = plan.step(suite);
        let command = &step.arguments;
        assert_eq!(step.budget.as_secs(), 510);

        assert!(command.contains(&"490s".to_owned()));
        assert!(command.contains(&format!(
            "type=bind,source=/project/results/{name},target=/results"
        )));
        assert!(
            command.contains(&"type=bind,source=/project/core,target=/project,readonly".to_owned())
        );
        let names: Vec<_> = command
            .windows(2)
            .filter(|pair| pair[0] == "--harness")
            .map(|pair| pair[1].clone())
            .collect();
        assert_eq!(names, suite.harnesses());
        selected.extend(names);
    }
    assert_eq!(selected, HARNESSES);
    Ok(())
}

#[test]
fn only_the_slot_report_uses_minisat() -> Result<(), ProofError> {
    use super::ProofSuite;
    let plan = CoreProofPlan::new("fixture", "/project/core", "/project/results", IMAGE)?;
    for suite in ProofSuite::ALL {
        let step = plan.step(suite);
        let solvers: Vec<_> = step
            .arguments
            .iter()
            .filter_map(|arg| arg.strip_prefix("--solver="))
            .collect();
        let expected = match suite {
            ProofSuite::Slots => "minisat",
            ProofSuite::Ownership | ProofSuite::Tones | ProofSuite::Media | ProofSuite::Phone => {
                "kissat"
            }
        };
        assert_eq!(solvers, [expected], "{suite:?}");
    }
    Ok(())
}

#[test]
fn disk_scratch_profile_preserves_the_bounded_complete_proof_run() -> Result<(), ProofError> {
    let plan = CoreProofPlan::new("fixture", "/project/core", "/project/results", IMAGE)?;
    for suite in super::ProofSuite::ALL {
        let run = plan.step(suite);
        let volumes: Vec<_> = run
            .arguments
            .iter()
            .filter(|value| value.starts_with("type=volume"))
            .collect();
        assert_eq!(volumes, ["type=volume,target=/tmp"]);
        assert!(!run.arguments.iter().any(|value| value == "--tmpfs"));
        let workers = match suite {
            super::ProofSuite::Ownership | super::ProofSuite::Phone => "2",
            super::ProofSuite::Tones | super::ProofSuite::Slots | super::ProofSuite::Media => "1",
        };
        let requested: Vec<_> = run
            .arguments
            .iter()
            .filter_map(|value| value.strip_prefix("--jobs="))
            .collect();
        assert_eq!(requested, [workers], "{suite:?}");
        for required in [
            "--rm",
            "--read-only",
            "--cpus=2",
            "--memory=2g",
            "--memory-swap=2g",
            "--env=TMPDIR=/tmp",
            "--target-dir=/tmp/target",
            "--env=CARGO_HOME=/tmp/cargo",
            "--env=CARGO_BUILD_JOBS=1",
            "--output-format=terse",
            "--harness-timeout=120s",
            "--export-json=/results/kani.json",
        ] {
            assert!(
                run.arguments.iter().any(|value| value == required),
                "{required}"
            );
        }
        let selected: Vec<_> = run
            .arguments
            .windows(2)
            .filter(|pair| pair[0] == "--harness")
            .map(|pair| pair[1].as_str())
            .collect();
        assert_eq!(selected, suite.harnesses());
        assert_eq!(run.budget.as_secs(), 510);
    }
    assert_eq!(
        plan.cleanup().arguments,
        [
            "rm",
            "--force",
            "--volumes",
            "rusterisk-core-proofs-fixture"
        ]
    );
    Ok(())
}

fn reverse_proof_order(source: &str) -> Result<Vec<String>, ProofError> {
    let parsed = syn::parse_file(source).map_err(ProofError::Syntax)?;
    Ok(parsed
        .items
        .iter()
        .rev()
        .filter_map(|item| {
            let syn::Item::Fn(function) = item else {
                return None;
            };
            function
                .attrs
                .iter()
                .any(|attribute| {
                    attribute.path().segments.len() == 2
                        && attribute.path().segments[0].ident == "kani"
                        && attribute.path().segments[1].ident == "proof"
                })
                .then(|| function.sig.ident.to_string())
        })
        .collect())
}

#[test]
fn the_memory_intensive_terminal_harness_is_defined_last_for_kani() -> Result<(), ProofError> {
    let source = include_str!("../../../crates/core/src/proofs.rs");
    let order = reverse_proof_order(source)?;
    assert_eq!(
        order.first().map(String::as_str),
        Some("terminal_release_is_absorbing")
    );
    Ok(())
}

#[test]
fn the_media_traces_run_before_the_symbolic_slot_checks() -> Result<(), ProofError> {
    let source = include_str!("../../../crates/core/src/proofs/media.rs");
    let order = reverse_proof_order(source)?;
    let traces = [
        "recording_is_exclusive_during_playback_until_it_finishes",
        "slot_reuse_cannot_move_new_playback_ahead_of_the_queue",
    ];
    assert_eq!(
        order.iter().take(2).map(String::as_str).collect::<Vec<_>>(),
        traces
    );
    Ok(())
}

#[test]
fn solver_profile_accepts_native_configuration_for_every_harness() -> Result<(), ProofError> {
    super::validate_results(&serde_json::to_vec(&complete()).map_err(ProofError::Json)?)
}

#[test]
fn solver_profile_rejects_incomplete_foreign_or_different_native_configuration(
) -> Result<(), ProofError> {
    let mut cases = Vec::new();
    let mut missing = complete();
    missing
        .as_object_mut()
        .ok_or(ProofError::Results)?
        .remove("cbmc")
        .ok_or(ProofError::Results)?;
    cases.push(missing);
    for solver in [serde_json::json!("minisat"), serde_json::Value::Null] {
        let mut changed = complete();
        changed["cbmc"][0]["configuration"]["solver"] = solver;
        cases.push(changed);
    }
    let mut absent = complete();
    absent["cbmc"]
        .as_array_mut()
        .ok_or(ProofError::Results)?
        .pop()
        .ok_or(ProofError::Results)?;
    cases.push(absent);
    let mut repeated = complete();
    repeated["cbmc"][1]["harness_id"] = HARNESSES[0].into();
    cases.push(repeated);
    let mut foreign = complete();
    foreign["cbmc"][0]["harness_id"] = "proofs::foreign".into();
    cases.push(foreign);
    for version in [serde_json::json!("4.0.0"), serde_json::Value::Null] {
        let mut changed = complete();
        changed["tools"]["solvers"][0]["version"] = version;
        cases.push(changed);
    }
    for rejected in cases {
        assert!(
            super::validate_results(&serde_json::to_vec(&rejected).map_err(ProofError::Json)?)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn renumbering_a_cover_at_the_same_position_does_not_prove_another_goal() -> Result<(), ProofError>
{
    let mut report = complete();
    let checks = &mut report["verification_results"]["results"][0]["checks"];
    let location = serde_json::json!({"file":"../src/proofs.rs","line":"1916","column":"9"});
    for index in [1, 2] {
        checks[index]["function"] = HARNESSES[0].into();
        checks[index]["location"] = location.clone();
    }
    assert_ne!(checks[1]["id"], checks[2]["id"]);
    let bytes = serde_json::to_vec(&report).map_err(ProofError::Json)?;
    assert!(super::validate_results(&bytes).is_err());
    Ok(())
}

#[test]
fn a_null_solver_version_and_a_missing_field_are_distinct() -> Result<(), ProofError> {
    let suite = super::ProofSuite::Slots;
    let mut native: serde_json::Value =
        serde_json::from_slice(&super::report_for(suite.harnesses())?).map_err(ProofError::Json)?;
    suite.validate(&serde_json::to_vec(&native).map_err(ProofError::Json)?)?;
    let version = native["tools"]["solvers"][0]
        .as_object_mut()
        .ok_or(ProofError::Results)?
        .remove("version")
        .ok_or(ProofError::Results)?;
    assert!(version.is_null());
    let bytes = serde_json::to_vec(&native).map_err(ProofError::Json)?;
    assert!(suite.validate(&bytes).is_err());
    Ok(())
}

#[test]
fn each_report_requires_exactly_the_expected_solver() -> Result<(), ProofError> {
    let suite = super::ProofSuite::Slots;
    let native: serde_json::Value =
        serde_json::from_slice(&super::report_for(suite.harnesses())?).map_err(ProofError::Json)?;
    let built_in = serde_json::json!({"name":"minisat", "version": null});
    let previous = serde_json::json!({"name":"cadical", "version": null});
    let external = serde_json::json!({"name":"kissat", "version":"4.0.1"});
    let wrong_version = serde_json::json!({"name":"minisat", "version":"6.11.0"});
    for tools in [
        &[][..],
        &[&built_in, &built_in],
        &[&built_in, &external],
        &[&external],
        &[&wrong_version],
    ] {
        let mut changed = native.clone();
        changed["tools"]["solvers"] = serde_json::to_value(tools).map_err(ProofError::Json)?;
        assert!(suite
            .validate(&serde_json::to_vec(&changed).map_err(ProofError::Json)?)
            .is_err());
    }
    for solver in [external, previous] {
        let mut swapped = native.clone();
        swapped["tools"]["solvers"] = serde_json::to_value([&solver]).map_err(ProofError::Json)?;
        for harness in swapped["cbmc"].as_array_mut().ok_or(ProofError::Results)? {
            harness["configuration"]["solver"] = solver["name"].clone();
        }
        assert!(suite
            .validate(&serde_json::to_vec(&swapped).map_err(ProofError::Json)?)
            .is_err());
    }
    Ok(())
}

#[test]
fn each_cover_must_belong_to_its_harness_and_source_module() -> Result<(), ProofError> {
    for (field, replacement) in [
        ("/function", HARNESSES[1]),
        ("/location/file", "../src/proofs/settings.rs"),
        ("/location/line", "0"),
        ("/location/column", "0"),
        ("/location/line", "absent"),
    ] {
        let mut report = complete();
        let check = &mut report["verification_results"]["results"][0]["checks"][1];
        *check.pointer_mut(field).ok_or(ProofError::Results)? = replacement.into();
        let bytes = serde_json::to_vec(&report).map_err(ProofError::Json)?;
        assert!(super::validate_results(&bytes).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn each_harness_must_report_the_pinned_cbmc_build() -> Result<(), ProofError> {
    for (field, replacement) in [
        ("/tools/cbmc", "6.11.0 (cbmc-6.10.0)"),
        ("/cbmc/0/cbmc_metadata/version", "6.10.0"),
    ] {
        let mut report = complete();
        *report.pointer_mut(field).ok_or(ProofError::Results)? = replacement.into();
        let bytes = serde_json::to_vec(&report).map_err(ProofError::Json)?;
        assert!(super::validate_results(&bytes).is_err(), "{field}");
    }
    let mut missing = complete();
    missing["cbmc"][1]
        .as_object_mut()
        .ok_or(ProofError::Results)?
        .remove("cbmc_metadata")
        .ok_or(ProofError::Results)?;
    let bytes = serde_json::to_vec(&missing).map_err(ProofError::Json)?;
    assert!(super::validate_results(&bytes).is_err());
    Ok(())
}
