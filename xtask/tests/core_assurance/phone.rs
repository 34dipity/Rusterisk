use super::{caught_report, mutants, IMAGE};
use xtask::core_assurance::{
    validate_mutation_inventory, validate_mutation_outcomes, AssuranceError, CoreAssurancePlan,
    Phase,
};

fn require_scope(
    file: &str,
    method: &str,
    label: &str,
    selectors: &[&str],
) -> Result<(), AssuranceError> {
    let plan = CoreAssurancePlan::new("fixture", "/core", "/state", IMAGE)?;
    for phase in [Phase::MutationInventory, Phase::Mutations] {
        let run = plan.step(phase);
        assert!(
            run.arguments
                .windows(2)
                .any(|pair| pair == ["--file", file]),
            "{file}"
        );
        let filter = run
            .arguments
            .windows(2)
            .find_map(|pair| (pair[0] == "--re").then_some(pair[1].as_str()))
            .ok_or(AssuranceError::Plan)?;
        for selector in selectors {
            assert!(filter.contains(selector), "{selector}");
        }
    }
    let cases = mutants();
    let targeted = |case: &serde_json::Value| {
        case["file"] == file && case["function"]["function_name"] == method
    };
    let missing: Vec<_> = cases.iter().filter(|case| !targeted(case)).collect();
    assert_eq!(missing.len() + 1, cases.len());
    assert!(matches!(
        validate_mutation_inventory(&serde_json::to_vec(&missing).map_err(AssuranceError::Json)?),
        Err(AssuranceError::MissingMutationScopes(labels)) if labels == [label]
    ));
    let inventory =
        validate_mutation_inventory(&serde_json::to_vec(&cases).map_err(AssuranceError::Json)?)?;
    let mut report = caught_report(&cases);
    for (index, case) in cases.iter().enumerate().filter(|(_, case)| targeted(case)) {
        let outcome = &mut report["outcomes"][index + 1];
        assert_eq!(outcome["scenario"]["Mutant"], *case);
        outcome["summary"] = serde_json::json!("Unviable");
        let build = serde_json::json!({"phase": "Build", "process_status": {"Failure": 101}});
        outcome["phase_results"] = serde_json::Value::Array([build].into());
    }
    report["caught"] = serde_json::json!(missing.len());
    report["unviable"] = serde_json::json!(cases.len() - missing.len());
    assert!(matches!(
        validate_mutation_outcomes(&serde_json::to_vec(&report).map_err(AssuranceError::Json)?, &inventory),
        Err(AssuranceError::UndetectedMutationScopes(labels)) if labels == [label]
    ));
    Ok(())
}

#[test]
fn mutations_require_detection_of_a_false_connection() -> Result<(), AssuranceError> {
    require_scope(
        "src/lib.rs",
        "Call::shares_connected_bridge",
        "connected media",
        &["shares_connected_bridge"],
    )
}

#[test]
fn mutations_require_a_caught_change_to_forwarding_admission() -> Result<(), AssuranceError> {
    require_scope(
        "src/forward_wait.rs",
        "ForwardWait::decide",
        "forwarding admission",
        &["ForwardWait::(new|required|wake|decide)"],
    )
}

#[test]
fn mutations_require_the_prepared_call_to_match_at_dispatch() -> Result<(), AssuranceError> {
    require_scope(
        "src/origin_admission.rs",
        "OriginPermit<K, R>::resolve",
        "prepared call identity",
        &["OriginPermit.*::resolve"],
    )
}

#[test]
fn mutations_distinguish_a_deferred_request_from_a_placed_call() -> Result<(), AssuranceError> {
    require_scope(
        "src/origin_admission.rs",
        "OriginRecord<R, S>::decide",
        "call retries",
        &["OriginRecord.*::decide"],
    )
}

#[test]
fn tone_completion_ownership_requires_its_own_caught_mutation() -> Result<(), AssuranceError> {
    require_scope(
        "src/digit_admission.rs",
        "DtmfOutbox::finish",
        "tone ownership",
        &["DtmfOutbox::(admit|finish|cancel)"],
    )
}

#[test]
fn recording_silence_needs_a_caught_mutation_in_its_own_scope() -> Result<(), AssuranceError> {
    require_scope(
        "src/recording_silence.rs",
        "RecordingTail::observe",
        "recording silence",
        &[
            "RecordingSilence::observe",
            "RecordingTail::(observe|trim_milliseconds)",
            "SilenceRun.*::observe",
        ],
    )
}
const OFFER_RULES: &str = "DestinationWait::(new|wake|wake_for_stream|fallback_time|queue_fallback_if_due|queue_for_closed_stream|take_fallback|observe)";

#[test]
fn reading_a_fallback_time_needs_a_separate_caught_mutation() -> Result<(), AssuranceError> {
    require_scope(
        "src/destination_wait.rs",
        "DestinationWait::fallback_time",
        "fallback time",
        &[OFFER_RULES],
    )
}

#[test]
fn a_caught_choice_mutation_cannot_replace_a_queued_fallback() -> Result<(), AssuranceError> {
    require_scope(
        "src/destination_wait.rs",
        "DestinationWait::queue_fallback_if_due",
        "queued fallback",
        &[OFFER_RULES],
    )
}
#[test]
fn queuing_a_fallback_cannot_replace_a_caught_dispatch_mutation() -> Result<(), AssuranceError> {
    require_scope(
        "src/destination_wait.rs",
        "DestinationWait::take_fallback",
        "fallback dispatch",
        &[OFFER_RULES],
    )
}

#[test]
fn losing_the_stream_requires_a_caught_scheduling_mutation() -> Result<(), AssuranceError> {
    require_scope(
        "src/destination_wait.rs",
        "DestinationWait::wake_for_stream",
        "app stream wake",
        &[OFFER_RULES],
    )
}

#[test]
fn a_closed_stream_requires_a_caught_app_selection_mutation() -> Result<(), AssuranceError> {
    require_scope(
        "src/destination_wait.rs",
        "DestinationWait::queue_for_closed_stream",
        "app stream closure",
        &[OFFER_RULES],
    )
}

#[test]
fn tone_admission_mutations_cannot_replace_scheduling_mutations() -> Result<(), AssuranceError> {
    require_scope(
        "src/digit_sequence.rs",
        "DtmfSequence::advance",
        "tone scheduling",
        &["DtmfSequence::(new|supported_by|advance|cancel)"],
    )
}

#[test]
fn recording_admission_requires_a_caught_change_of_its_own() -> Result<(), AssuranceError> {
    require_scope(
        "src/recording_session.rs",
        "RecordingSession::end",
        "recording admission",
        &["RecordingSession::(pending|ending|accepts_refusal|admit|end|release|finish)"],
    )
}

#[test]
fn app_media_changes_require_a_caught_mutation_of_their_own() -> Result<(), AssuranceError> {
    require_scope(
        "src/call_binding.rs",
        "CallBinding<K>::media_permitted",
        "app media settings",
        &["CallBinding.*::media_permitted"],
    )
}

#[test]
fn a_handoff_needs_a_caught_change_to_the_channel_match() -> Result<(), AssuranceError> {
    require_scope(
        "src/call_binding.rs",
        "CallBinding<K>::handoff",
        "app call handoff",
        &["CallBinding.*::handoff"],
    )
}

#[test]
fn playback_order_needs_a_caught_change_to_the_queue_selection() -> Result<(), AssuranceError> {
    require_scope(
        "src/media_tasks.rs",
        "MediaTasks::next_playback",
        "playback order",
        &["MediaTasks::next_playback"],
    )
}

#[test]
fn starting_or_pausing_a_task_needs_a_caught_transition_change() -> Result<(), AssuranceError> {
    require_scope(
        "src/media_tasks.rs",
        "MediaTasks::start",
        "media task transitions",
        &["MediaTasks::(start|pause|resume)"],
    )
}
