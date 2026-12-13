use xtask::core_assurance::{
    normalize_manifest, validate_miri_discovery, validate_miri_execution,
    validate_mutation_inventory, validate_mutation_outcomes, AssuranceError, CoreAssurancePlan,
    Phase,
};

const IMAGE: &str = "registry.example/core-assurance@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const EXPECTED_FILTER: &str = concat!(
    "(Call::(apply|claim_connection|join|leave|shares_connected_bridge)",
    "|DestinationWait::(new|wake|wake_for_stream|fallback_time|queue_fallback_if_due|queue_for_closed_stream|take_fallback|observe)",
    "|MediaTasks::(reserve|index|cancel|finish)",
    "|MediaTasks::next_playback",
    "|MediaTasks::(start|pause|resume)",
    "|RecordingSession::(pending|ending|accepts_refusal|admit|end|release|finish)",
    "|RecordingSilence::observe",
    "|RecordingTail::(observe|trim_milliseconds)",
    "|SilenceRun.*::observe",
    "|DtmfOutbox::(admit|finish|cancel)",
    "|DtmfSequence::(new|supported_by|advance|cancel)",
    "|OriginRecord.*::decide",
    "|OriginPermit.*::resolve",
    "|CallBinding.*::handoff",
    "|CallBinding.*::media_permitted",
    "|ForwardWait::(new|required|wake|decide)",
    "|DialFork::(answer|failed|tick|cancel)",
    "|InviteProgress::(update|is_cancelled)",
    "|PeerMediaDirection::(reciprocal|intersection|peer_limit_after_local_answer|allows_answer|can_send|can_receive|restrict)",
    "|TransferAdmission::(start|wake|status)",
    "|TransferSchedule::(start|live|refresh|current|wake|advance)",
    "|Transfer::(begin|finish|recover|participant_ended)",
    "|AttendedTransfer::(begin|finish|participant_ended)",
    "|OwnedCallPair::(new|participant_ended|retire)",
    "|SettingsLifetimes::(slot|available|prepare|cancel|commit|retain|retain_unpublished|release)",
    "|SettingsError::into_reference",
    "|CallTable.*::(available|admit|teardown|await_media|acknowledge)",
    "|Teardown.*::next)\\b",
);
#[path = "core_assurance/phone.rs"]
mod phone;
#[path = "core_assurance/settings.rs"]
mod settings;

#[test]
fn only_the_mutation_loop_builds_in_a_private_volume() -> Result<(), AssuranceError> {
    use xtask::core_assurance::FieldMutation;
    let plan = CoreAssurancePlan::new("fixture", "/core", "/state", IMAGE)?;
    let phases = [
        Phase::MiriSetup,
        Phase::MiriInventory,
        Phase::MiriTests,
        Phase::MutationInventory,
        Phase::Mutations,
    ]
    .into_iter()
    .chain(
        FieldMutation::ALL
            .into_iter()
            .flat_map(|field| [Phase::FieldBuild(field), Phase::FieldTests(field)]),
    );
    for phase in phases {
        let step = plan.step(phase);
        let mounts: Vec<_> = step
            .arguments
            .windows(2)
            .filter(|pair| pair[0] == "--mount")
            .map(|pair| pair[1].as_str())
            .collect();
        let mut expected = Vec::from([
            "type=bind,source=/core,target=/project,readonly",
            "type=bind,source=/state,target=/state",
        ]);
        let dirs = if phase == Phase::Mutations {
            expected.push("type=volume,target=/var/tmp");
            assert!(step
                .arguments
                .iter()
                .any(|arg| arg == "--output=/state/results"));
            [
                "--env=CARGO_TARGET_DIR=/var/tmp/target",
                "--env=TMPDIR=/var/tmp",
            ]
        } else {
            [
                "--env=CARGO_TARGET_DIR=/state/target",
                "--env=TMPDIR=/state/tmp",
            ]
        };
        assert_eq!(mounts, expected, "{}", phase.label());
        let actual: Vec<_> = step
            .arguments
            .iter()
            .map(String::as_str)
            .filter(|arg| {
                arg.starts_with("--env=CARGO_TARGET_DIR=") || arg.starts_with("--env=TMPDIR=")
            })
            .collect();
        assert_eq!(actual, dirs, "{}", phase.label());
    }
    Ok(())
}

#[test]
fn core_assurance_phases_bound_resources_and_own_cleanup() -> Result<(), AssuranceError> {
    let plan = CoreAssurancePlan::new("fixture", "/core", "/state", IMAGE)?;
    for phase in [
        Phase::MiriSetup,
        Phase::MiriInventory,
        Phase::MiriTests,
        Phase::MutationInventory,
        Phase::Mutations,
    ] {
        let step = plan.step(phase);
        for required in [
            "--rm",
            "--pull=never",
            "--cpus=2",
            "--memory=2g",
            "--memory-swap=2g",
            "--pids-limit=256",
            "--read-only",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            IMAGE,
        ] {
            assert!(
                step.arguments.iter().any(|argument| argument == required),
                "{required}"
            );
        }
        assert!(step.budget.as_secs() <= 900);
        assert!(plan
            .cleanup(phase)
            .arguments
            .iter()
            .any(|argument| argument.starts_with("rusterisk-core-assurance-fixture-")));
    }
    for phase in [
        Phase::MiriInventory,
        Phase::MiriTests,
        Phase::MutationInventory,
        Phase::Mutations,
    ] {
        assert!(plan
            .step(phase)
            .arguments
            .iter()
            .any(|argument| argument == "--network=none"));
    }
    let tests = plan.step(Phase::MiriTests);
    for required in [
        "+nightly-2026-08-21",
        "miri",
        "--tests",
        "--test-threads=1",
        "--format=json",
        "--env=MIRI_SYSROOT=/state/miri",
    ] {
        assert!(
            tests.arguments.iter().any(|argument| argument == required),
            "{required}"
        );
    }
    let mutation = plan.step(Phase::Mutations);
    assert!(!mutation
        .arguments
        .iter()
        .any(|argument| argument == "--in-place"));
    for required in [
        "mutants",
        "--jobs=1",
        "--jobserver-tasks=1",
        "--baseline=run",
        "--timeout=30",
        "--build-timeout=60",
        "--no-shuffle",
        "src/destination_wait.rs",
        "src/origin_admission.rs",
        "src/call_binding.rs",
        "src/forward_wait.rs",
        "src/dial_fork.rs",
        "src/transfer.rs",
        "src/attended_transfer.rs",
        "src/owned_call_pair.rs",
        "src/call_table.rs",
        "src/settings_lifetimes.rs",
        EXPECTED_FILTER,
    ] {
        assert!(
            mutation
                .arguments
                .iter()
                .any(|argument| argument == required),
            "{required}"
        );
    }
    assert!(CoreAssurancePlan::new("fixture", "/core", "/state", "latest").is_err());
    assert!(CoreAssurancePlan::new("../escape", "/core", "/state", IMAGE).is_err());
    Ok(())
}

#[test]
fn the_assurance_manifest_binds_all_actual_core_test_targets() -> Result<(), AssuranceError> {
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/core");
    let mut targets = std::collections::BTreeSet::new();
    for entry in std::fs::read_dir(core.join("tests"))? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            targets.insert(
                path.file_stem()
                    .and_then(|name| name.to_str())
                    .ok_or(AssuranceError::Manifest)?
                    .to_owned(),
            );
        }
    }
    let source = std::fs::read_to_string(core.join("assurance/Cargo.toml"))?;
    let normalized = normalize_manifest(&source, &targets)?;
    let value: toml::Table = toml::from_str(&normalized).map_err(|_| AssuranceError::Manifest)?;
    assert_eq!(
        value
            .get("lib")
            .and_then(|value| value.get("path"))
            .and_then(toml::Value::as_str),
        Some("src/lib.rs")
    );
    for rejected in [
        source.replace("../src/lib.rs", "../src/model.rs"),
        source.replace("../tests/media_tasks.rs", "../tests/fake.rs"),
        source.replace("name = \"media_tasks\"", "name = \"not_selected\""),
        format!("{source}\n[dependencies]\nmodel = \"1\"\n"),
    ] {
        assert!(normalize_manifest(&rejected, &targets).is_err());
    }
    Ok(())
}

const DISCOVERY: &str = concat!(
    "{\"type\":\"suite\",\"event\":\"discovery\"}\n",
    "{\"type\":\"test\",\"event\":\"discovered\",\"name\":\"terminal\",\"ignore\":false}\n",
    "{\"type\":\"test\",\"event\":\"discovered\",\"name\":\"ownership\",\"ignore\":false}\n",
    "{\"type\":\"suite\",\"event\":\"completed\",\"tests\":2,\"benchmarks\":0,\"total\":2,\"ignored\":0}\n",
);
const EXECUTION: &str = concat!(
    "{\"type\":\"suite\",\"event\":\"started\",\"test_count\":2}\n",
    "{\"type\":\"test\",\"event\":\"started\",\"name\":\"terminal\"}\n",
    "{\"type\":\"test\",\"event\":\"ok\",\"name\":\"terminal\"}\n",
    "{\"type\":\"test\",\"event\":\"started\",\"name\":\"ownership\"}\n",
    "{\"type\":\"test\",\"event\":\"ok\",\"name\":\"ownership\"}\n",
    "{\"type\":\"suite\",\"event\":\"ok\",\"passed\":2,\"failed\":0,\"ignored\":0,\"measured\":0,\"filtered_out\":0}\n",
);

#[test]
fn miri_requires_every_discovered_test_to_run_without_skips() -> Result<(), AssuranceError> {
    let expected = ["terminal".to_owned(), "ownership".to_owned()]
        .into_iter()
        .collect();
    let inventory = validate_miri_discovery(DISCOVERY.as_bytes(), &expected, 1)?;
    validate_miri_execution(EXECUTION.as_bytes(), &inventory)?;
    for rejected in [
        DISCOVERY.replace("false", "true"),
        DISCOVERY.replace("ownership", "terminal"),
        DISCOVERY.replace("\"tests\":2", "\"tests\":0"),
        String::new(),
    ] {
        assert!(validate_miri_discovery(rejected.as_bytes(), &expected, 1).is_err());
    }
    for rejected in [
        EXECUTION.replace("\"filtered_out\":0", "\"filtered_out\":1"),
        EXECUTION.replace(
            "\"event\":\"ok\",\"name\":\"ownership\"",
            "\"event\":\"ignored\",\"name\":\"ownership\"",
        ),
        EXECUTION.replace("ownership", "terminal"),
        EXECUTION.replace("\"failed\":0", "\"failed\":1"),
        String::new(),
    ] {
        assert!(validate_miri_execution(rejected.as_bytes(), &inventory).is_err());
    }
    Ok(())
}

fn mutants() -> Vec<serde_json::Value> {
    let methods = [
        ("src/lib.rs", "Call::apply"),
        ("src/lib.rs", "Call::claim_connection"),
        ("src/destination_wait.rs", "DestinationWait::observe"),
        ("src/lib.rs", "Call::join"),
        ("src/lib.rs", "Call::shares_connected_bridge"),
        ("src/media_tasks.rs", "MediaTasks::cancel"),
        ("src/media_tasks.rs", "MediaTasks::next_playback"),
        ("src/media_tasks.rs", "MediaTasks::start"),
        ("src/recording_session.rs", "RecordingSession::end"),
        ("src/recording_silence.rs", "RecordingTail::observe"),
        ("src/digit_admission.rs", "DtmfOutbox::finish"),
        ("src/digit_sequence.rs", "DtmfSequence::advance"),
        ("src/origin_admission.rs", "OriginRecord<R, S>::decide"),
        ("src/origin_admission.rs", "OriginPermit<K, R>::resolve"),
        ("src/forward_wait.rs", "ForwardWait::decide"),
        ("src/dial_fork.rs", "DialFork::answer"),
        ("src/transfer.rs", "Transfer::begin"),
        ("src/transfer.rs", "Transfer::finish"),
        ("src/transfer.rs", "Transfer::recover"),
        ("src/transfer.rs", "Transfer::participant_ended"),
        ("src/attended_transfer.rs", "AttendedTransfer::begin"),
        ("src/attended_transfer.rs", "AttendedTransfer::finish"),
        (
            "src/attended_transfer.rs",
            "AttendedTransfer::participant_ended",
        ),
        ("src/call_table.rs", "CallTable<N>::admit"),
        ("src/owned_call_pair.rs", "OwnedCallPair::new"),
        ("src/owned_call_pair.rs", "OwnedCallPair::participant_ended"),
        ("src/owned_call_pair.rs", "OwnedCallPair::retire"),
        ("src/settings_lifetimes.rs", "SettingsLifetimes::slot"),
        ("src/call_binding.rs", "CallBinding<K>::handoff"),
        ("src/call_binding.rs", "CallBinding<K>::media_permitted"),
        ("src/settings_lifetimes.rs", "SettingsLifetimes::available"),
        ("src/settings_lifetimes.rs", "SettingsLifetimes::prepare"),
        ("src/settings_lifetimes.rs", "SettingsLifetimes::cancel"),
        ("src/settings_lifetimes.rs", "SettingsLifetimes::commit"),
        ("src/settings_lifetimes.rs", "SettingsLifetimes::retain"),
        (
            "src/settings_lifetimes.rs",
            "SettingsLifetimes::retain_unpublished",
        ),
        ("src/settings_lifetimes.rs", "SettingsLifetimes::release"),
        ("src/settings_lifetimes.rs", "SettingsError::into_reference"),
        (
            "src/destination_wait.rs",
            "DestinationWait::queue_fallback_if_due",
        ),
        ("src/destination_wait.rs", "DestinationWait::take_fallback"),
        (
            "src/destination_wait.rs",
            "DestinationWait::wake_for_stream",
        ),
        (
            "src/destination_wait.rs",
            "DestinationWait::queue_for_closed_stream",
        ),
        ("src/destination_wait.rs", "DestinationWait::fallback_time"),
        ("src/invite_progress.rs", "InviteProgress::update"),
        ("src/invite_progress.rs", "InviteProgress::is_cancelled"),
        ("src/peer_media.rs", "PeerMediaDirection::reciprocal"),
        ("src/peer_media.rs", "PeerMediaDirection::intersection"),
        (
            "src/peer_media.rs",
            "PeerMediaDirection::peer_limit_after_local_answer",
        ),
        ("src/peer_media.rs", "PeerMediaDirection::allows_answer"),
        ("src/peer_media.rs", "PeerMediaDirection::can_send"),
        ("src/peer_media.rs", "PeerMediaDirection::can_receive"),
        ("src/peer_media.rs", "PeerMediaDirection::restrict"),
        ("src/transfer_schedule.rs", "TransferAdmission::start"),
        ("src/transfer_schedule.rs", "TransferAdmission::wake"),
        ("src/transfer_schedule.rs", "TransferAdmission::status"),
        ("src/transfer_schedule.rs", "TransferSchedule::start"),
        ("src/transfer_schedule.rs", "TransferSchedule::live"),
        ("src/transfer_schedule.rs", "TransferSchedule::refresh"),
        ("src/transfer_schedule.rs", "TransferSchedule::current"),
        ("src/transfer_schedule.rs", "TransferSchedule::wake"),
        ("src/transfer_schedule.rs", "TransferSchedule::advance"),
    ];
    methods
        .into_iter()
        .enumerate()
        .map(|(index, (file, function))| {
            serde_json::json!({
                "name": format!("{file}:{}:1: representative {function}", index + 1),
                "file": file,
                "function": {"function_name": function},
                "replacement": "false"
            })
        })
        .collect()
}

#[test]
fn transfer_notifications_cannot_substitute_for_request_deadlines() -> Result<(), AssuranceError> {
    let mut missing = mutants();
    missing.retain(|mutant| {
        !mutant["function"]["function_name"]
            .as_str()
            .is_some_and(|name| name.starts_with("TransferAdmission::"))
    });
    let error =
        validate_mutation_inventory(&serde_json::to_vec(&missing).map_err(AssuranceError::Json)?)
            .err()
            .ok_or(AssuranceError::Inventory)?;
    assert!(
        error.to_string().contains("transfer request deadlines"),
        "{error}"
    );
    Ok(())
}

#[test]
fn phone_decisions_need_distinct_mutation_scopes_and_matching_selectors(
) -> Result<(), AssuranceError> {
    let plan = CoreAssurancePlan::new("fixture", "/core", "/state", IMAGE)?;
    let all = mutants();
    for (file, label) in [
        ("src/invite_progress.rs", "invitation progress"),
        ("src/peer_media.rs", "media direction"),
        ("src/transfer_schedule.rs", "transfer notification timing"),
    ] {
        for phase in [Phase::MutationInventory, Phase::Mutations] {
            let args = &plan.step(phase).arguments;
            assert!(
                args.windows(2).any(|pair| pair == ["--file", file]),
                "{file}"
            );
            assert!(args
                .windows(2)
                .any(|pair| pair == ["--re", EXPECTED_FILTER]));
        }
        let mut missing = all.clone();
        missing.retain(|mutant| mutant["file"] != file);
        let error = validate_mutation_inventory(
            &serde_json::to_vec(&missing).map_err(AssuranceError::Json)?,
        )
        .err()
        .ok_or(AssuranceError::Inventory)?;
        assert!(error.to_string().contains(label), "{error}");
    }
    Ok(())
}

#[test]
fn other_mutation_scopes_cannot_replace_owned_pair_coverage() -> Result<(), AssuranceError> {
    let mut prior = mutants();
    prior.retain(|mutant| mutant["file"] != "src/owned_call_pair.rs");
    let error =
        validate_mutation_inventory(&serde_json::to_vec(&prior).map_err(AssuranceError::Json)?)
            .err()
            .ok_or(AssuranceError::Inventory)?;
    assert!(error.to_string().contains("paired call ownership"));
    Ok(())
}

#[test]
fn both_mutation_phases_select_the_owned_pair_file_and_all_three_methods(
) -> Result<(), AssuranceError> {
    let plan = CoreAssurancePlan::new("fixture", "/core", "/state", IMAGE)?;
    for phase in [Phase::MutationInventory, Phase::Mutations] {
        let step = plan.step(phase);
        let selector = step
            .arguments
            .windows(2)
            .find_map(|pair| (pair[0] == "--re").then_some(pair[1].as_str()))
            .ok_or(AssuranceError::Plan)?;
        assert!(selector.contains("OwnedCallPair::(new|participant_ended|retire)"));
        assert!(step
            .arguments
            .windows(2)
            .any(|pair| pair == ["--file", "src/owned_call_pair.rs"]));
    }
    Ok(())
}

#[test]
fn every_owned_pair_mutation_selector_names_an_actual_nonconstant_method(
) -> Result<(), AssuranceError> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../crates/core/src/owned_call_pair.rs");
    let file = syn::parse_file(&std::fs::read_to_string(path)?).map_err(AssuranceError::Syntax)?;
    let mut methods = std::collections::BTreeSet::new();
    for item in file.items {
        if let syn::Item::Impl(implementation) = item {
            if matches!(&*implementation.self_ty, syn::Type::Path(path) if path.path.is_ident("OwnedCallPair"))
            {
                for item in implementation.items {
                    if let syn::ImplItem::Fn(function) = item {
                        if function.sig.constness.is_none() {
                            methods.insert(format!("OwnedCallPair::{}", function.sig.ident));
                        }
                    }
                }
            }
        }
    }
    let selected: std::collections::BTreeSet<String> = mutants()
        .iter()
        .filter(|mutant| mutant["file"] == "src/owned_call_pair.rs")
        .map(|mutant| {
            mutant["function"]["function_name"]
                .as_str()
                .map(str::to_owned)
                .ok_or(AssuranceError::Inventory)
        })
        .collect::<Result<_, _>>()?;
    assert_eq!(methods, selected);
    Ok(())
}

#[test]
fn other_mutation_scopes_cannot_replace_attended_coverage() -> Result<(), AssuranceError> {
    let mut prior = mutants();
    prior.retain(|mutant| mutant["file"] != "src/attended_transfer.rs");
    let error =
        validate_mutation_inventory(&serde_json::to_vec(&prior).map_err(AssuranceError::Json)?)
            .err()
            .ok_or(AssuranceError::Inventory)?;
    assert!(error.to_string().contains("attended transfer ownership"));
    Ok(())
}

#[test]
fn both_mutation_phases_select_the_attended_file_and_all_three_methods(
) -> Result<(), AssuranceError> {
    let plan = CoreAssurancePlan::new("fixture", "/core", "/state", IMAGE)?;
    for phase in [Phase::MutationInventory, Phase::Mutations] {
        let step = plan.step(phase);
        let selector = step
            .arguments
            .windows(2)
            .find_map(|pair| (pair[0] == "--re").then_some(pair[1].as_str()))
            .ok_or(AssuranceError::Plan)?;
        assert!(selector.contains("AttendedTransfer::(begin|finish|participant_ended)"));
        assert!(step
            .arguments
            .windows(2)
            .any(|pair| pair == ["--file", "src/attended_transfer.rs"]));
    }
    Ok(())
}

#[test]
fn every_attended_mutation_selector_names_an_actual_nonconstant_method(
) -> Result<(), AssuranceError> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../crates/core/src/attended_transfer.rs");
    let file = syn::parse_file(&std::fs::read_to_string(path)?).map_err(AssuranceError::Syntax)?;
    let mut methods = std::collections::BTreeSet::new();
    for item in file.items {
        if let syn::Item::Impl(implementation) = item {
            if matches!(&*implementation.self_ty, syn::Type::Path(path) if path.path.is_ident("AttendedTransfer"))
            {
                for item in implementation.items {
                    if let syn::ImplItem::Fn(function) = item {
                        if function.sig.constness.is_none() {
                            methods.insert(format!("AttendedTransfer::{}", function.sig.ident));
                        }
                    }
                }
            }
        }
    }
    let selected: std::collections::BTreeSet<String> = mutants()
        .iter()
        .filter(|mutant| mutant["file"] == "src/attended_transfer.rs")
        .map(|mutant| {
            mutant["function"]["function_name"]
                .as_str()
                .map(str::to_owned)
                .ok_or(AssuranceError::Inventory)
        })
        .collect::<Result<_, _>>()?;
    assert_eq!(methods, selected);
    Ok(())
}

#[test]
fn the_other_mutation_scopes_cannot_replace_transfer_coverage() -> Result<(), AssuranceError> {
    let mut old = mutants();
    old.retain(|mutant| mutant["file"] != "src/transfer.rs");
    assert!(
        validate_mutation_inventory(&serde_json::to_vec(&old).map_err(AssuranceError::Json)?)
            .is_err()
    );
    Ok(())
}

#[test]
fn both_mutation_phases_select_the_transfer_file_and_all_four_methods() -> Result<(), AssuranceError>
{
    let plan = CoreAssurancePlan::new("fixture", "/core", "/state", IMAGE)?;
    for phase in [Phase::MutationInventory, Phase::Mutations] {
        let step = plan.step(phase);
        let selector = step
            .arguments
            .windows(2)
            .find_map(|pair| (pair[0] == "--re").then_some(pair[1].as_str()))
            .ok_or(AssuranceError::Plan)?;
        assert!(selector.contains("Transfer::(begin|finish|recover|participant_ended)"));
        assert!(step
            .arguments
            .windows(2)
            .any(|pair| pair == ["--file", "src/transfer.rs"]));
    }
    Ok(())
}

#[test]
fn every_transfer_mutation_selector_names_an_actual_nonconstant_method(
) -> Result<(), AssuranceError> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/core/src/transfer.rs");
    let source = std::fs::read_to_string(path)?;
    let file = syn::parse_file(&source).map_err(AssuranceError::Syntax)?;
    let mut methods = std::collections::BTreeSet::new();
    for item in file.items {
        if let syn::Item::Impl(implementation) = item {
            if matches!(&*implementation.self_ty, syn::Type::Path(path) if path.path.is_ident("Transfer"))
            {
                for item in implementation.items {
                    if let syn::ImplItem::Fn(function) = item {
                        if function.sig.constness.is_none() {
                            methods.insert(format!("Transfer::{}", function.sig.ident));
                        }
                    }
                }
            }
        }
    }
    let selected: std::collections::BTreeSet<String> = mutants()
        .iter()
        .filter(|mutant| mutant["file"] == "src/transfer.rs")
        .map(|mutant| {
            mutant["function"]["function_name"]
                .as_str()
                .map(str::to_owned)
                .ok_or(AssuranceError::Inventory)
        })
        .collect::<Result<_, _>>()?;
    assert_eq!(methods, selected);
    Ok(())
}

fn phases(success: bool) -> Vec<serde_json::Value> {
    [serde_json::json!({"phase":"Build", "process_status":"Success"}), serde_json::json!({"phase":"Test", "process_status":if success { serde_json::json!("Success") } else { serde_json::json!({"Failure":101}) }})].into_iter().collect()
}

fn caught_report(mutants: &[serde_json::Value]) -> serde_json::Value {
    let mut outcomes: Vec<serde_json::Value> = [serde_json::json!({"scenario":"Baseline", "summary":"Success", "phase_results":phases(true)})].into_iter().collect();
    outcomes.extend(mutants.iter().map(|mutant| serde_json::json!({"scenario":{"Mutant":mutant}, "summary":"CaughtMutant", "phase_results":phases(false)})));
    serde_json::json!({"cargo_mutants_version":"27.1.0", "end_time":"2026-11-16T00:00:00Z", "total_mutants":mutants.len(), "missed":0, "caught":mutants.len(), "timeout":0, "unviable":0, "success":0, "outcomes":outcomes})
}

#[test]
fn mutation_results_require_a_complete_inventory_and_a_successful_baseline(
) -> Result<(), AssuranceError> {
    let mutants = mutants();
    let inventory_json = serde_json::to_vec(&mutants).map_err(AssuranceError::Json)?;
    let inventory = validate_mutation_inventory(&inventory_json)?;
    let complete = caught_report(&mutants);
    validate_mutation_outcomes(
        &serde_json::to_vec(&complete).map_err(AssuranceError::Json)?,
        &inventory,
    )?;
    assert!(validate_mutation_inventory(b"[]").is_err());
    assert!(validate_mutation_inventory(
        &serde_json::to_vec(&mutants[1..]).map_err(AssuranceError::Json)?
    )
    .is_err());
    for (pointer, value) in [
        ("/cargo_mutants_version", serde_json::json!("27.0.0")),
        ("/end_time", serde_json::Value::Null),
        ("/total_mutants", serde_json::json!(0)),
        ("/missed", serde_json::json!(1)),
        ("/timeout", serde_json::json!(1)),
        ("/outcomes/0/summary", serde_json::json!("Failure")),
        ("/outcomes/1/summary", serde_json::json!("MissedMutant")),
        (
            "/outcomes/1/phase_results/1/process_status",
            serde_json::json!("Success"),
        ),
        (
            "/outcomes/1/scenario/Mutant/name",
            serde_json::json!("unexpected"),
        ),
    ] {
        let mut rejected = complete.clone();
        *rejected
            .pointer_mut(pointer)
            .ok_or(AssuranceError::Results)? = value;
        assert!(
            validate_mutation_outcomes(
                &serde_json::to_vec(&rejected).map_err(AssuranceError::Json)?,
                &inventory
            )
            .is_err(),
            "{pointer}"
        );
    }
    Ok(())
}

#[test]
fn the_mutation_inventory_requires_a_ringing_decision() -> Result<(), AssuranceError> {
    let mut missing = mutants();
    missing.retain(|mutant| mutant["file"] != "src/dial_fork.rs");
    let error =
        validate_mutation_inventory(&serde_json::to_vec(&missing).map_err(AssuranceError::Json)?)
            .err()
            .ok_or(AssuranceError::Inventory)?;
    assert!(error.to_string().contains("ringing branches"));
    Ok(())
}

#[test]
fn mutation_inventory_names_the_missing_or_unrecognized_invariant() -> Result<(), AssuranceError> {
    let mut missing = mutants();
    missing.retain(|mutant| mutant["file"] != "src/destination_wait.rs");
    let error =
        validate_mutation_inventory(&serde_json::to_vec(&missing).map_err(AssuranceError::Json)?)
            .err()
            .ok_or(AssuranceError::Inventory)?;
    assert!(error.to_string().contains("destination choice"));
    let mut unknown = mutants();
    unknown.push(serde_json::json!({"name":"src/destination_wait.rs:999:1: unknown", "file":"src/destination_wait.rs", "function":{"function_name":"Other::observe"}, "replacement":"false"}));
    let error =
        validate_mutation_inventory(&serde_json::to_vec(&unknown).map_err(AssuranceError::Json)?)
            .err()
            .ok_or(AssuranceError::Inventory)?;
    assert!(error.to_string().contains("src/destination_wait.rs"));
    assert!(error.to_string().contains("Other::observe"));
    let error = validate_mutation_inventory(b"[]")
        .err()
        .ok_or(AssuranceError::Inventory)?;
    assert!(error.to_string().contains("empty"));
    Ok(())
}

#[test]
fn mutation_results_name_invariants_without_a_caught_viable_mutation() -> Result<(), AssuranceError>
{
    let mutants = mutants();
    let inventory =
        validate_mutation_inventory(&serde_json::to_vec(&mutants).map_err(AssuranceError::Json)?)?;
    let mut report = caught_report(&mutants);
    report["caught"] = serde_json::json!(mutants.len() - 1);
    report["unviable"] = serde_json::json!(1);
    report["outcomes"][1]["summary"] = serde_json::json!("Unviable");
    report["outcomes"][1]["phase_results"] = serde_json::Value::Array(
        [serde_json::json!({"phase":"Build", "process_status":{"Failure":101}})].into(),
    );
    let error = validate_mutation_outcomes(
        &serde_json::to_vec(&report).map_err(AssuranceError::Json)?,
        &inventory,
    )
    .err()
    .ok_or(AssuranceError::Results)?;
    assert!(error.to_string().contains("terminal cleanup"));
    Ok(())
}

#[test]
fn six_caught_scopes_cannot_replace_a_viable_transfer_mutation() -> Result<(), AssuranceError> {
    let mutants = mutants();
    let inventory =
        validate_mutation_inventory(&serde_json::to_vec(&mutants).map_err(AssuranceError::Json)?)?;
    let mut report = caught_report(&mutants);
    let mut unviable = 0;
    for (index, mutant) in mutants.iter().enumerate() {
        if mutant["file"] == "src/transfer.rs" {
            report["outcomes"][index + 1]["summary"] = serde_json::json!("Unviable");
            report["outcomes"][index + 1]["phase_results"] = serde_json::Value::Array(
                [serde_json::json!({"phase":"Build", "process_status":{"Failure":101}})].into(),
            );
            unviable += 1;
        }
    }
    report["caught"] = serde_json::json!(mutants.len() - unviable);
    report["unviable"] = serde_json::json!(unviable);
    let error = validate_mutation_outcomes(
        &serde_json::to_vec(&report).map_err(AssuranceError::Json)?,
        &inventory,
    )
    .err()
    .ok_or(AssuranceError::Results)?;
    assert!(error.to_string().contains("transfer ownership"));
    Ok(())
}

#[test]
fn other_caught_scopes_cannot_replace_a_viable_attended_mutation() -> Result<(), AssuranceError> {
    let mutants = mutants();
    let inventory =
        validate_mutation_inventory(&serde_json::to_vec(&mutants).map_err(AssuranceError::Json)?)?;
    let mut report = caught_report(&mutants);
    let mut unviable = 0;
    for (index, mutant) in mutants.iter().enumerate() {
        if mutant["file"] == "src/attended_transfer.rs" {
            report["outcomes"][index + 1]["summary"] = serde_json::json!("Unviable");
            report["outcomes"][index + 1]["phase_results"] = serde_json::Value::Array(
                [serde_json::json!({"phase":"Build", "process_status":{"Failure":101}})].into(),
            );
            unviable += 1;
        }
    }
    report["caught"] = serde_json::json!(mutants.len() - unviable);
    report["unviable"] = serde_json::json!(unviable);
    let error = validate_mutation_outcomes(
        &serde_json::to_vec(&report).map_err(AssuranceError::Json)?,
        &inventory,
    )
    .err()
    .ok_or(AssuranceError::Results)?;
    assert!(error.to_string().contains("attended transfer ownership"));
    Ok(())
}

#[test]
fn other_caught_scopes_cannot_replace_a_viable_owned_pair_mutation() -> Result<(), AssuranceError> {
    let mutants = mutants();
    let inventory =
        validate_mutation_inventory(&serde_json::to_vec(&mutants).map_err(AssuranceError::Json)?)?;
    let mut report = caught_report(&mutants);
    let mut unviable = 0;
    for (index, mutant) in mutants.iter().enumerate() {
        if mutant["file"] == "src/owned_call_pair.rs" {
            report["outcomes"][index + 1]["summary"] = serde_json::json!("Unviable");
            report["outcomes"][index + 1]["phase_results"] = serde_json::Value::Array(
                [serde_json::json!({"phase":"Build", "process_status":{"Failure":101}})].into(),
            );
            unviable += 1;
        }
    }
    report["caught"] = serde_json::json!(mutants.len() - unviable);
    report["unviable"] = serde_json::json!(unviable);
    let error = validate_mutation_outcomes(
        &serde_json::to_vec(&report).map_err(AssuranceError::Json)?,
        &inventory,
    )
    .err()
    .ok_or(AssuranceError::Results)?;
    assert!(error.to_string().contains("paired call ownership"));
    Ok(())
}
