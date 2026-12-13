use xtask::core_proofs::{
    validate_manifest, validate_results, CoreProofPlan, ProofError, ProofSuite, HARNESSES,
    HARNESS_COVERS,
};

fn validate_harnesses(source: &str) -> Result<(), ProofError> {
    xtask::core_proofs::validate_harnesses(source, |name| {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/core/src/proofs");
        std::fs::read_to_string(dir.join(format!("{name}.rs"))).map_err(ProofError::Io)
    })
}

const IMAGE: &str = "registry.example/core-proofs@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
#[path = "core_proofs/execution_profile.rs"]
mod execution_profile;
#[path = "core_proofs/settings.rs"]
mod settings;
#[path = "core_proofs/transition_bounds.rs"]
mod transition_bounds;
const SLOT_HARNESSES: [&str; 3] = [
    "proofs::media_release_follows_every_teardown_step",
    "proofs::a_call_generation_releases_its_slot_once",
    "proofs::stale_media_notices_preserve_the_reused_slot",
];
const TRANSFER_HARNESSES: [&str; 4] = [
    "proofs::failed_transfers_restore_only_the_original_live_pair",
    "proofs::transfer_completion_is_absorbing",
    "proofs::transfer_observations_stay_in_their_generation",
    "proofs::transfer_detachment_preserves_live_calls",
];
const ATTENDED_HARNESSES: [&str; 3] = [
    "proofs::attended_handoff_preserves_calls_and_bridge_ownership",
    "proofs::attended_progress_stays_in_the_current_generation",
    "proofs::attended_completion_is_absorbing",
];
const PAIR_HARNESSES: [&str; 3] = [
    "proofs::owned_pair_departures_stay_with_the_current_bridge_and_generations",
    "proofs::owned_pair_release_is_absorbing",
    "proofs::restored_calls_ignore_retired_bridges_after_a_second_transfer",
];
const WAKE_HARNESSES: [&str; 4] = [
    "proofs::destination_waits_expire_at_their_reported_deadline",
    "proofs::dial_forks_change_only_at_their_wake",
    "proofs::a_destination_decision_absorbs_every_later_event",
    "proofs::digit_sequences_change_only_at_their_wake",
];

fn requires(contracts: &[&str]) -> Result<(), ProofError> {
    let plan = CoreProofPlan::new("fixture", "/project/core", "/project/results", IMAGE)?;
    let runs = ProofSuite::ALL.map(|suite| plan.step(suite));
    for contract in contracts {
        assert!(
            runs.iter().any(|run| run
                .arguments
                .windows(2)
                .any(|pair| pair == ["--harness", *contract])),
            "{contract}"
        );
    }
    Ok(())
}

#[test]
fn each_call_sequence_runs_with_every_declared_outcome() -> Result<(), ProofError> {
    let sequences = [
        (
            ProofSuite::Phone,
            "proofs::transfer::a_pending_transfer_distinguishes_trying_from_the_final_reply_deadline",
            10,
        ),
        (
            ProofSuite::Phone,
            "proofs::calls::only_a_first_alert_rings_and_cancellation_waits_for_progress",
            16,
        ),
        (
            ProofSuite::Phone,
            "proofs::audio::peer_reoffers_preserve_local_limits_and_allow_resume",
            12,
        ),
        (
            ProofSuite::Phone,
            "proofs::audio::answers_obey_the_unicast_direction_rules_and_local_mute",
            16,
        ),
        (
            ProofSuite::Phone,
            "proofs::transfer::queued_ringing_yields_to_expiry_and_final_results",
            14,
        ),
        (
            ProofSuite::Phone,
            "proofs::transfer::a_refresh_preserves_known_progress_only_within_the_live_interval",
            12,
        ),
        (
            ProofSuite::Phone,
            "proofs::transfer::transfer_admission_and_reports_distinguish_refusal_from_failure",
            14,
        ),
        (
            ProofSuite::Phone,
            "proofs::transfer::failed_transfers_keep_audio_controls_through_resume",
            10,
        ),
        (
            ProofSuite::Phone,
            "proofs::digits::rejected_commands_preserve_pending_tones_and_the_next_token",
            8,
        ),
        (
            ProofSuite::Phone,
            "proofs::digits::the_first_tone_waits_for_its_deadline_without_wrapping",
            10,
        ),
        (
            ProofSuite::Phone,
            "proofs::origination::reordered_reservations_cannot_place_the_same_call_twice",
            12,
        ),
        (
            ProofSuite::Slots,
            "proofs::slots::a_media_release_preserves_a_live_call_in_any_other_slot",
            9,
        ),
        (
            ProofSuite::Slots,
            "proofs::settings::cancelled_reloads_never_reuse_a_generation_at_the_counter_limit",
            9,
        ),
        (
            ProofSuite::Phone,
            "proofs::forwarding::crossed_answers_keep_the_first_winner_until_hangup",
            11,
        ),
        (
            ProofSuite::Slots,
            "proofs::slots::overlapping_teardowns_wait_for_their_own_media_before_reuse",
            9,
        ),
        (
            ProofSuite::Phone,
            "proofs::transfer::a_transfer_requires_the_same_answered_pair_as_the_bridge",
            9,
        ),
        (
            ProofSuite::Phone,
            "proofs::transfer::retired_legs_cannot_end_an_attended_handoff",
            10,
        ),
        (
            ProofSuite::Phone,
            "proofs::forwarding::two_failed_phones_advance_once_unless_the_caller_hangs_up",
            11,
        ),
        (
            ProofSuite::Phone,
            "proofs::recording::only_nonempty_voice_resets_a_live_silence_interval",
            11,
        ),
        (
            ProofSuite::Ownership,
            "proofs::calls::every_call_operation_preserves_the_lifecycle_invariant",
            14,
        ),
        (
            ProofSuite::Tones,
            "proofs::digits::a_drained_outbox_issues_each_token_once_until_exhaustion",
            9,
        ),
        (
            ProofSuite::Ownership,
            "proofs::terminal_release_is_absorbing",
            10,
        ),
    ];
    for (suite, name, covers) in sequences {
        requires(&[name])?;
        assert!(suite.harnesses().contains(&name), "{name}");
        assert!(HARNESS_COVERS.contains(&(name, covers)), "{name}");
    }
    Ok(())
}

#[test]
fn native_proofs_cover_app_handoffs_under_all_media_settings() -> Result<(), ProofError> {
    let name = "proofs::calls::app_handoffs_preserve_the_first_channel_and_media_setting";
    requires(&[name])?;
    assert!(HARNESS_COVERS.contains(&(name, 14)));
    Ok(())
}

#[test]
fn native_proofs_cover_each_recording_admission_and_stop_transition() -> Result<(), ProofError> {
    let name = "proofs::recording::recording_results_follow_admission_and_the_first_stop";
    requires(&[name])?;
    assert!(HARNESS_COVERS.contains(&(name, 25)));
    Ok(())
}

#[test]
fn native_proofs_require_two_offers_on_one_app_stream() -> Result<(), ProofError> {
    let name =
        "proofs::forwarding::a_closed_stream_wakes_all_pending_offers_without_repeating_dispatch";
    requires(&[name])?;
    assert!(ProofSuite::Phone.harnesses().contains(&name));
    assert!(HARNESS_COVERS.contains(&(name, 10)));
    Ok(())
}

#[test]
fn native_proofs_require_the_app_identity_for_each_stream_closure() -> Result<(), ProofError> {
    let name = "proofs::forwarding::only_a_matching_stream_closure_can_queue_a_pending_offer_once";
    requires(&[name])?;
    assert!(ProofSuite::Phone.harnesses().contains(&name));
    assert!(HARNESS_COVERS.contains(&(name, 11)));
    Ok(())
}

#[test]
fn native_proofs_require_the_fallback_time_and_single_dispatch() -> Result<(), ProofError> {
    let name =
        "proofs::forwarding::fallback_dispatch_keeps_the_first_due_time_and_runs_at_most_once";
    requires(&[name])?;
    assert!(ProofSuite::Phone.harnesses().contains(&name));
    assert!(HARNESS_COVERS.contains(&(name, 13)));
    Ok(())
}

#[test]
fn native_proofs_check_forwarding_at_full_occupancy() -> Result<(), ProofError> {
    let fallback =
        "proofs::forwarding::a_late_app_choice_cannot_replace_a_waiting_group_or_extend_its_deadline";
    requires(&[
        "proofs::forwarding::forwarding_requires_slots_and_invitation_room_before_one_deadline",
        fallback,
    ])?;
    assert!(HARNESS_COVERS.contains(&(fallback, 10)));
    Ok(())
}

#[test]
fn every_proof_needs_a_condition_that_kani_can_attribute_to_the_harness() -> Result<(), ProofError>
{
    let source = include_str!("../../crates/core/src/proofs.rs");
    let (head, rest) = source
        .split_once("fn connection_claims_are_exclusive() {")
        .ok_or(ProofError::Harnesses)?;
    let (_, tail) = rest
        .split_once("kani::cover!(answered);")
        .ok_or(ProofError::Harnesses)?;
    for replacement in [
        "assert_eq!(answered, true);",
        "assert_ne!(answered, false);",
        "assert!(answered, \"answered\");",
        "assert!(true);",
        "assert!((!false), \"always\");",
        "assert_eq!(1, 1);",
        "assert_ne!(true, false);",
    ] {
        let changed = format!("{head}fn connection_claims_are_exclusive() {{ let answered: bool = kani::any(); {replacement} kani::cover!(answered);{tail}");
        assert!(
            matches!(validate_harnesses(&changed), Err(ProofError::MissingAssertion(name)) if name == "proofs::connection_claims_are_exclusive"),
            "{replacement}"
        );
    }
    Ok(())
}

#[test]
fn native_proofs_bind_each_reservation_to_its_prepared_request() -> Result<(), ProofError> {
    let name =
        "proofs::origination::dispatch_requires_a_live_permit_for_the_same_app_call_and_request";
    requires(&[name])?;
    assert!(ProofSuite::Phone.harnesses().contains(&name));
    assert!(HARNESS_COVERS.contains(&(name, 16)));
    Ok(())
}

#[test]
fn native_proofs_check_call_reservations_before_dialing() -> Result<(), ProofError> {
    requires(&["proofs::origination::only_fresh_or_matching_deferred_requests_can_dial"])
}

#[test]
fn native_proofs_keep_a_queued_fallback_until_admission_or_cancellation() -> Result<(), ProofError>
{
    requires(&["proofs::a_queued_fallback_survives_reconnects_until_dispatch_or_cancellation"])
}

#[test]
fn native_proofs_check_competing_phones_and_late_replies() -> Result<(), ProofError> {
    requires(&[
        "proofs::dial_capacity_and_clock_determine_initial_ownership",
        "proofs::dial_replies_cannot_cross_calls_or_destinations",
        "proofs::dial_steps_decide_once_and_release_exactly_the_other_phones",
        "proofs::branch_failures_have_an_order_independent_outcome",
    ])
}

#[test]
fn native_proofs_intersect_peer_permissions_and_local_audio_controls() -> Result<(), ProofError> {
    requires(&["proofs::audio::media_never_bypasses_local_or_peer_restrictions"])
}

#[test]
fn native_proofs_check_each_call_event_and_its_effect() -> Result<(), ProofError> {
    requires(&["proofs::calls::signaling_preserves_the_lifecycle_and_releases_once"])
}

#[test]
fn native_proofs_require_both_media_paths_on_the_current_bridge() -> Result<(), ProofError> {
    requires(&["proofs::calls::connected_media_requires_two_live_phones_on_the_requested_bridge"])
}

#[test]
fn native_proofs_keep_hold_and_mute_independent() -> Result<(), ProofError> {
    requires(&[
        "proofs::calls::hold_and_resume_retain_media_permissions",
        "proofs::calls::audio_control_changes_only_the_requested_directions",
    ])
}

#[test]
fn native_proofs_keep_claims_and_bridges_with_their_live_call() -> Result<(), ProofError> {
    requires(&[
        "proofs::calls::a_media_notification_cannot_claim_or_answer_a_call",
        "proofs::calls::only_the_current_bridge_can_detach_a_live_call",
    ])
}

#[test]
fn native_proofs_keep_pause_and_mute_independent() -> Result<(), ProofError> {
    requires(&["proofs::recording::pausing_and_muting_preserve_each_other"])
}

#[test]
fn native_proofs_respect_recording_time_boundaries() -> Result<(), ProofError> {
    requires(&["proofs::recording::only_active_time_counts_toward_the_recording_limit"])
}

#[test]
fn native_proofs_retain_silence_across_zero_time_and_pause() -> Result<(), ProofError> {
    requires(&["proofs::recording::resumed_silence_starts_at_the_first_active_interval"])
}

#[test]
fn native_proofs_check_admission_across_all_call_slots() -> Result<(), ProofError> {
    requires(&["proofs::slots::admission_is_exclusive_in_each_of_the_sixty_four_slots"])
}

#[test]
fn native_proofs_check_both_dtmf_conversions() -> Result<(), ProofError> {
    requires(&["proofs::digits::dtmf_events_and_symbols_match_the_telephone_event_table"])
}

#[test]
fn native_proofs_compare_split_and_combined_recording_intervals() -> Result<(), ProofError> {
    requires(&["proofs::recording::splitting_active_time_preserves_the_recording_clock"])
}

#[test]
fn native_proofs_select_the_earliest_live_deadline() -> Result<(), ProofError> {
    requires(&["proofs::wake::every_wake_merge_preserves_the_first_due_event"])
}

#[test]
fn native_proofs_isolate_teardown_across_competing_generations() -> Result<(), ProofError> {
    requires(&["proofs::slots::competing_teardowns_do_not_remove_a_different_generation"])
}

#[test]
fn native_proofs_match_settings_for_every_slot() -> Result<(), ProofError> {
    requires(&["proofs::settings::lookup_matches_domain_slot_and_generation_at_full_capacity"])
}

#[test]
fn native_proofs_bound_the_saved_silent_tail() -> Result<(), ProofError> {
    requires(&["proofs::recording::paused_input_never_increases_the_recorded_trim"])
}

#[test]
fn native_proofs_preserve_silence_across_frame_boundaries() -> Result<(), ProofError> {
    requires(&["proofs::recording::frame_boundaries_preserve_silent_samples_until_expiry"])
}

#[test]
fn native_proofs_check_playback_order_in_every_queue_position() -> Result<(), ProofError> {
    let name = "proofs::media::only_the_earliest_playback_is_ready_across_all_eight_slots";
    requires(&[name])?;
    assert!(HARNESS_COVERS.contains(&(name, 9)));
    Ok(())
}

#[test]
fn native_proofs_check_media_reservation_at_both_capacity_limits() -> Result<(), ProofError> {
    let name = "proofs::media::a_media_reservation_requires_space_and_a_fresh_sequence";
    requires(&[name])?;
    assert!(HARNESS_COVERS.contains(&(name, 8)));
    Ok(())
}

#[test]
fn native_proofs_check_media_starts_in_occupied_queues() -> Result<(), ProofError> {
    let name = "proofs::media::a_media_start_changes_only_the_eligible_task";
    requires(&[name])?;
    assert!(HARNESS_COVERS.contains(&(name, 10)));
    Ok(())
}

#[test]
fn native_proofs_check_which_media_task_can_pause_or_resume() -> Result<(), ProofError> {
    let name = "proofs::media::only_a_started_task_can_be_paused_or_resumed";
    requires(&[name])?;
    assert!(HARNESS_COVERS.contains(&(name, 10)));
    Ok(())
}

#[test]
fn native_proofs_check_media_completion_before_cancellation() -> Result<(), ProofError> {
    let name = "proofs::media::completion_and_cancellation_release_each_media_slot_once";
    requires(&[name])?;
    assert!(HARNESS_COVERS.contains(&(name, 9)));
    Ok(())
}

#[test]
fn native_proofs_preserve_playback_order_after_slot_reuse() -> Result<(), ProofError> {
    requires(&["proofs::media::slot_reuse_cannot_move_new_playback_ahead_of_the_queue"])
}

#[test]
fn native_proofs_check_admission_at_every_phone_command_length() -> Result<(), ProofError> {
    requires(&["proofs::digits::admission_requires_every_key_in_a_full_command"])
}

#[test]
fn native_proofs_check_every_key_deadline_and_the_final_pause() -> Result<(), ProofError> {
    requires(&["proofs::digits::every_key_position_obeys_the_send_deadline_and_final_pause"])
}

#[test]
fn native_proofs_match_the_negotiated_phone_events() -> Result<(), ProofError> {
    requires(&["proofs::digits::every_requested_key_must_be_supported_before_admission"])
}

#[test]
fn native_proofs_reject_partial_keypad_scheduling() -> Result<(), ProofError> {
    requires(&["proofs::digits::clock_overflow_never_consumes_a_tone"])
}

#[test]
fn native_proofs_keep_call_milestones_distinct() -> Result<(), ProofError> {
    requires(&[
        "proofs::progress::accepted_answered_and_connected_are_independent_until_completion",
    ])
}

#[test]
fn native_proofs_check_all_tone_slots_across_reuse_and_cancellation() -> Result<(), ProofError> {
    requires(&["proofs::digits::stale_tone_completions_never_free_a_reused_slot"])
}

#[test]
fn native_proofs_check_recording_exclusivity_during_playback() -> Result<(), ProofError> {
    requires(&["proofs::media::recording_is_exclusive_during_playback_until_it_finishes"])
}

#[test]
fn native_proofs_check_recording_stop_keys() -> Result<(), ProofError> {
    requires(&["proofs::digits::recording_stop_keys_accept_only_the_configured_events"])
}

#[test]
fn native_proofs_check_reuse_only_after_matching_media_release() -> Result<(), ProofError> {
    requires(&[
        "proofs::slots::media_acknowledgement_allows_only_a_newer_generation_in_the_same_slot",
    ])
}

#[test]
fn native_proofs_check_sample_boundaries_when_recording_resumes() -> Result<(), ProofError> {
    requires(&["proofs::recording::resume_starts_a_fresh_sample_interval_after_any_nonempty_pause"])
}

#[test]
fn native_proofs_require_the_matching_teardown_slot() -> Result<(), ProofError> {
    requires(&["proofs::slots::a_completed_teardown_requires_the_matching_ending_slot"])
}

#[test]
fn native_proofs_protect_every_retained_settings_slot_across_publication() -> Result<(), ProofError>
{
    requires(&[
        "proofs::settings::a_retained_generation_survives_publication_from_any_settings_slot",
    ])
}

#[test]
fn native_proofs_keep_unpublished_settings_private() -> Result<(), ProofError> {
    requires(&["proofs::settings::unpublished_settings_never_replace_the_current_generation"])
}

#[test]
fn native_proofs_link_acknowledgement_to_every_slot_of_the_released_table() -> Result<(), ProofError>
{
    requires(&[
        "proofs::slots::acknowledgement_records_the_released_generation_and_preserves_other_slots",
    ])
}

#[test]
fn native_proofs_cover_the_start_and_end_of_media_ownership() -> Result<(), ProofError> {
    requires(&[
        "proofs::slots::completed_cleanup_places_only_the_live_generation_in_media_wait",
        "proofs::slots::released_slots_ignore_duplicate_media_and_teardown_notices",
    ])
}

#[test]
fn native_proofs_reject_completions_from_the_wrong_call_or_sequence() -> Result<(), ProofError> {
    requires(&["proofs::digits::tone_completions_require_both_the_call_generation_and_sequence"])
}

#[test]
fn the_native_plan_selects_every_wake_contract() -> Result<(), ProofError> {
    requires(&WAKE_HARNESSES)
}

#[test]
fn the_native_plan_selects_every_owned_pair_contract() -> Result<(), ProofError> {
    requires(&PAIR_HARNESSES)
}

#[test]
fn the_native_plan_selects_every_attended_transfer_contract() -> Result<(), ProofError> {
    requires(&ATTENDED_HARNESSES)
}

#[test]
fn the_native_plan_selects_every_transfer_contract() -> Result<(), ProofError> {
    requires(&TRANSFER_HARNESSES)
}

#[test]
fn core_proofs_pin_the_source_image_scope_and_resource_limits() -> Result<(), ProofError> {
    let plan = CoreProofPlan::new("fixture", "/project/core", "/project/results", IMAGE)?;
    for suite in ProofSuite::ALL {
        let run = plan.step(suite);
        assert!(!run
            .arguments
            .iter()
            .any(|value| matches!(value.as_str(), "--locked" | "--offline")));
        for argument in [
            "--pull=never",
            "--cpus=2",
            "--memory=2g",
            "--memory-swap=2g",
            "--pids-limit=256",
            "--network=none",
            "--read-only",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--env=CARGO_HOME=/tmp/cargo",
            "--ulimit",
            "fsize=134217728:134217728",
            "--env=CARGO_BUILD_JOBS=1",
            "--output-format=terse",
            "--harness-timeout=120s",
            "--exact",
            "/project/proofs/Cargo.toml",
            "--target-dir=/tmp/target",
            "--export-json=/results/kani.json",
        ] {
            assert!(
                run.arguments.iter().any(|value| value == argument),
                "{argument}"
            );
        }
        assert!(run
            .arguments
            .iter()
            .any(|value| value == "type=bind,source=/project/core,target=/project,readonly"));
        assert!(run.arguments.iter().any(|value| value == IMAGE));
        assert_eq!(run.budget.as_secs(), 510);
        assert_eq!(
            run.arguments
                .iter()
                .filter(|value| value.as_str() == "--harness")
                .count(),
            suite.harnesses().len()
        );
        for &harness in suite.harnesses() {
            assert!(run.arguments.iter().any(|value| value == harness));
            assert!(harness.starts_with("proofs::"));
        }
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
    for image in ["registry.example/core-proofs:latest", "@sha256:0123", "registry.example/core-proofs@sha256:invalid", "registry.example/core-proofs@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdeg"] {
        assert!(CoreProofPlan::new("fixture", "/project/core", "/project/results", image).is_err());
    }
    assert!(CoreProofPlan::new("../escape", "/project/core", "/project/results", IMAGE).is_err());
    assert!(CoreProofPlan::new("fixture", "/project,core", "/project/results", IMAGE).is_err());
    Ok(())
}

#[path = "../src/core_proofs/runner/tests/export.rs"]
mod export;

fn complete() -> serde_json::Value {
    export::report(HARNESS_COVERS)
}

fn report_for(selected: &[&str]) -> Result<Vec<u8>, ProofError> {
    let scope: Vec<_> = HARNESS_COVERS
        .iter()
        .copied()
        .filter(|(name, _)| selected.contains(name))
        .collect();
    assert_eq!(scope.len(), selected.len());
    serde_json::to_vec(&export::report(&scope)).map_err(ProofError::Json)
}

#[test]
fn native_reports_must_match_their_assigned_suite() -> Result<(), ProofError> {
    let mut assigned = Vec::new();
    for suite in ProofSuite::ALL {
        let names = suite.harnesses();
        assigned.extend_from_slice(names);
        suite.validate(&report_for(names)?)?;
        assert!(suite.validate(&report_for(&names[1..])?).is_err());
        assert!(suite.validate(&report_for(&HARNESSES)?).is_err());
        let mut substituted = names.to_vec();
        substituted[0] = HARNESSES
            .iter()
            .copied()
            .find(|name| !names.contains(name))
            .ok_or(ProofError::Harnesses)?;
        assert!(suite.validate(&report_for(&substituted)?).is_err());
    }
    assert_eq!(assigned, HARNESSES);
    Ok(())
}

#[test]
fn unreached_goals_identify_the_harness_check_and_source_line() -> Result<(), ProofError> {
    for status in ["Unsatisfiable", "Uncovered", "Unreachable"] {
        let mut report = complete();
        let check = &mut report["verification_results"]["results"][0]["checks"][1];
        check["status"] = status.into();
        check["location"] = serde_json::json!({"file":"src/proofs.rs","line":"127","column":"9"});
        let counts = &mut report["property_details"][0]["property_details"];
        counts["satisfied"] = (HARNESS_COVERS[0].1 - 1).into();
        counts[status.to_ascii_lowercase()] = 1.into();
        let Err(error) = validate_results(&serde_json::to_vec(&report).map_err(ProofError::Json)?)
        else {
            return Err(ProofError::Results);
        };
        let failure = error.to_string();
        assert!(failure.contains(HARNESSES[0]), "{failure}");
        assert!(failure.contains("cover check 2"), "{failure}");
        assert!(failure.contains("line 127"), "{failure}");
    }
    Ok(())
}

#[test]
fn implicit_checks_cannot_replace_a_harness_condition() -> Result<(), ProofError> {
    let mut report = complete();
    validate_results(&serde_json::to_vec(&report).map_err(ProofError::Json)?)?;
    for description in [
        "attempt to add with overflow",
        "index out of bounds",
        "assertion failed:  ",
        "assertion failed: (!false)",
        "assertion failed: true",
        "assertion failed: 42",
    ] {
        report["verification_results"]["results"][0]["checks"][0]["description"] =
            description.into();
        assert!(
            validate_results(&serde_json::to_vec(&report).map_err(ProofError::Json)?).is_err(),
            "{description}"
        );
    }
    report["verification_results"]["results"][0]["checks"][0]["description"] =
        serde_json::Value::Null;
    assert!(validate_results(&serde_json::to_vec(&report).map_err(ProofError::Json)?).is_err());
    Ok(())
}

#[test]
fn two_success_results_cannot_count_the_same_assertion_twice() -> Result<(), ProofError> {
    let mut report = complete();
    let checks = report["verification_results"]["results"][0]["checks"]
        .as_array_mut()
        .ok_or(ProofError::Results)?;
    let mut extra = checks[0].clone();
    extra["id"] = (checks.len() + 1).into();
    checks.push(extra);
    let count = checks.len();
    let totals = &mut report["property_details"][0]["property_details"];
    totals["total_properties"] = count.into();
    totals["passed"] = 2.into();
    assert!(validate_results(&serde_json::to_vec(&report).map_err(ProofError::Json)?).is_err());
    Ok(())
}

#[test]
fn a_successful_assertion_must_belong_to_the_named_harness() -> Result<(), ProofError> {
    let report = complete();
    for (path, value) in [
        ("/function", serde_json::json!(HARNESSES[1])),
        ("/function", serde_json::Value::Null),
        ("/location/file", serde_json::json!("../src/lib.rs")),
        ("/location/line", serde_json::json!("0")),
        ("/location/column", serde_json::json!("?")),
        ("/location", serde_json::Value::Null),
    ] {
        let mut changed = report.clone();
        let assertion = &mut changed["verification_results"]["results"][0]["checks"][0];
        *assertion.pointer_mut(path).ok_or(ProofError::Results)? = value;
        assert!(
            validate_results(&serde_json::to_vec(&changed).map_err(ProofError::Json)?).is_err(),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn an_unreachable_condition_identifies_the_proof_to_fix() -> Result<(), ProofError> {
    let mut report = complete();
    report["verification_results"]["results"][0]["checks"][0]["status"] = "Unreachable".into();
    let counts = &mut report["property_details"][0]["property_details"];
    counts["unreachable"] = 1.into();
    counts["passed"] = 0.into();
    let Err(error) = validate_results(&serde_json::to_vec(&report).map_err(ProofError::Json)?)
    else {
        return Err(ProofError::Results);
    };
    let message = error.to_string();
    assert!(message.contains(HARNESSES[0]), "{message}");
    assert!(message.contains("assert!"), "{message}");
    Ok(())
}

#[test]
fn cover_success_never_substitutes_for_a_safety_check() -> Result<(), ProofError> {
    let mut report = complete();
    let checks = report
        .pointer_mut("/verification_results/results/0/checks")
        .and_then(serde_json::Value::as_array_mut)
        .ok_or(ProofError::Results)?;
    let id = checks.len() + 1;
    checks.push(serde_json::json!({"id": id, "category":"unwind", "status":"Satisfied"}));
    let counts = &mut report["property_details"][0]["property_details"];
    counts["total_properties"] = id.into();
    counts["satisfied"] = (id - 1).into();
    assert!(validate_results(&serde_json::to_vec(&report).map_err(ProofError::Json)?).is_err());
    Ok(())
}

#[test]
fn each_harness_must_account_for_every_property_status() -> Result<(), ProofError> {
    let mut report = complete();
    report["property_details"]
        .as_array_mut()
        .ok_or(ProofError::Results)?
        .reverse();
    validate_results(&serde_json::to_vec(&report).map_err(ProofError::Json)?)?;
    for field in [
        "failed",
        "unreachable",
        "undetermined",
        "solver_error",
        "unsatisfiable",
        "uncovered",
        "total_properties",
        "passed",
        "satisfied",
        "covered",
    ] {
        let mut rejected = report.clone();
        rejected["property_details"][0]["property_details"][field] = 999.into();
        assert!(
            validate_results(&serde_json::to_vec(&rejected).map_err(ProofError::Json)?).is_err(),
            "{field}"
        );
    }
    let mut repeated = report.clone();
    repeated["property_details"][0] = report["property_details"][1].clone();
    assert!(validate_results(&serde_json::to_vec(&repeated).map_err(ProofError::Json)?).is_err());
    report["property_details"]
        .as_array_mut()
        .ok_or(ProofError::Results)?
        .clear();
    assert!(validate_results(&serde_json::to_vec(&report).map_err(ProofError::Json)?).is_err());
    Ok(())
}

#[test]
fn every_harness_must_report_no_verification_error() -> Result<(), ProofError> {
    let mut report = complete();
    let errors = report["error_details"]
        .as_array_mut()
        .ok_or(ProofError::Results)?;
    errors.reverse();
    validate_results(&serde_json::to_vec(&report).map_err(ProofError::Json)?)?;
    for (pointer, value) in [
        ("/error_details/0/has_errors", serde_json::json!(true)),
        (
            "/error_details/0/harness_id",
            report["error_details"][1]["harness_id"].clone(),
        ),
        (
            "/error_details/0/harness_id",
            serde_json::json!("unexpected"),
        ),
        ("/error_details", serde_json::json!([])),
    ] {
        let mut rejected = report.clone();
        *rejected.pointer_mut(pointer).ok_or(ProofError::Results)? = value;
        assert!(
            validate_results(&serde_json::to_vec(&rejected).map_err(ProofError::Json)?).is_err(),
            "{pointer}"
        );
    }
    Ok(())
}

#[test]
fn repeating_one_reached_goal_cannot_stand_in_for_another() -> Result<(), ProofError> {
    let mut report = complete();
    let checks = report
        .pointer_mut("/verification_results/results/0/checks")
        .and_then(serde_json::Value::as_array_mut)
        .ok_or(ProofError::Results)?;
    let [_, first, second, ..] = checks.as_mut_slice() else {
        return Err(ProofError::Results);
    };
    *second = first.clone();
    let bytes = serde_json::to_vec(&report).map_err(ProofError::Json)?;
    assert!(validate_results(&bytes).is_err());
    Ok(())
}

#[test]
fn historical_sets_of_successful_proofs_remain_incomplete() -> Result<(), ProofError> {
    let mut scope = Vec::from([
        "proofs::terminal_release_is_absorbing",
        "proofs::connection_claims_are_exclusive",
        "proofs::bridge_membership_is_exclusive",
        "proofs::cancellation_releases_every_media_slot",
        "proofs::media_tokens_do_not_cross_generations",
    ]);
    for addition in [
        TRANSFER_HARNESSES.as_slice(),
        ATTENDED_HARNESSES.as_slice(),
        PAIR_HARNESSES.as_slice(),
        settings::SETTINGS.as_slice(),
        WAKE_HARNESSES.as_slice(),
        SLOT_HARNESSES.as_slice(),
    ] {
        assert!(validate_results(&report_for(&scope)?).is_err());
        scope.extend_from_slice(addition);
    }
    for name in &scope {
        assert!(HARNESSES.contains(name), "{name}");
    }
    Ok(())
}

#[test]
fn a_consistent_report_missing_any_one_harness_is_incomplete() -> Result<(), ProofError> {
    validate_results(&report_for(&HARNESSES)?)?;
    for missing in HARNESSES {
        let selected: Vec<_> = HARNESSES
            .into_iter()
            .filter(|name| *name != missing)
            .collect();
        assert!(
            validate_results(&report_for(&selected)?).is_err(),
            "{missing}"
        );
    }
    Ok(())
}

#[test]
fn a_single_reached_goal_cannot_replace_every_terminal_case() -> Result<(), ProofError> {
    let mut reduced = complete();
    let terminal = reduced["verification_results"]["results"]
        .as_array_mut()
        .and_then(|results| {
            results
                .iter_mut()
                .find(|item| item["harness_id"] == "proofs::terminal_release_is_absorbing")
        })
        .ok_or(ProofError::Results)?;
    terminal["checks"]
        .as_array_mut()
        .ok_or(ProofError::Results)?
        .truncate(2);
    assert!(validate_results(&serde_json::to_vec(&reduced).map_err(ProofError::Json)?).is_err());
    Ok(())
}

#[test]
fn only_complete_current_version_results_with_reachable_contracts_pass() -> Result<(), ProofError> {
    let complete = complete();
    validate_results(&serde_json::to_vec(&complete).map_err(ProofError::Json)?)?;
    for (pointer, value) in [
        ("/metadata/kani_version", serde_json::json!("0.67.0")),
        ("/tools/cbmc", serde_json::json!("6.10.0")),
        (
            "/tools/rustc",
            serde_json::json!("rustc 1.100.0-nightly (000000000 2026-08-20)"),
        ),
        (
            "/verification_results/summary/total_harnesses",
            serde_json::json!(0),
        ),
        (
            "/verification_results/summary/executed",
            serde_json::json!(0),
        ),
        (
            "/verification_results/summary/status",
            serde_json::json!("completed_with_fail_fast"),
        ),
        (
            "/verification_results/results/0/status",
            serde_json::json!("Failure"),
        ),
        (
            "/verification_results/results/0/checks/0/status",
            serde_json::json!("Undetermined"),
        ),
        (
            "/verification_results/results/0/checks/1/status",
            serde_json::json!("Unsatisfiable"),
        ),
        (
            "/verification_results/results/0/harness_id",
            serde_json::json!("unexpected"),
        ),
        (
            "/verification_results/results/0/checks",
            serde_json::json!([]),
        ),
    ] {
        let mut rejected = complete.clone();
        *rejected.pointer_mut(pointer).ok_or(ProofError::Results)? = value;
        assert!(
            validate_results(&serde_json::to_vec(&rejected).map_err(ProofError::Json)?).is_err(),
            "{pointer}"
        );
    }
    assert!(validate_results(b"{}").is_err());
    let mut unreachable = complete.clone();
    unreachable["verification_results"]["results"][0]["checks"]
        .as_array_mut()
        .ok_or(ProofError::Results)?
        .push(serde_json::json!({"status":"Unreachable", "category":"cover"}));
    assert!(
        validate_results(&serde_json::to_vec(&unreachable).map_err(ProofError::Json)?).is_err()
    );
    Ok(())
}

#[test]
fn a_proof_module_cannot_hide_an_unselected_contract() {
    let source = include_str!("../../crates/core/src/proofs.rs");
    for extra in [
        "mod unlisted;",
        "mod hidden { #[kani::proof] #[kani::unwind(2)] fn never_run() { assert!(false); } }",
    ] {
        let changed = format!("{source}\n{extra}");
        assert!(validate_harnesses(&changed).is_err(), "{extra}");
    }
}

#[test]
fn macro_arguments_cannot_narrow_the_proof_domain() {
    let source = include_str!("../../crates/core/src/proofs.rs");
    for body in [
        "assert!({ kani::assume(false); true });",
        "assert!(matches!({ kani::r#assume(false); 0 }, 0));",
        "kani::cover!({ kani::assume(false); true });",
        "kani::r#assume(false);",
    ] {
        let changed = format!("{source}\nfn helper() {{ {body} }}");
        assert!(
            matches!(validate_harnesses(&changed), Err(ProofError::Harnesses)),
            "{body}"
        );
    }
}

#[test]
fn conditional_attributes_cannot_substitute_a_different_proof() {
    let source = include_str!("../../crates/core/src/proofs.rs");
    for attribute in [
        "#[cfg_attr(kani, kani::stub(real, replacement))]",
        "#[cfg_attr(kani, kani::should_panic)]",
        "#[cfg_attr(kani, kani::proof)]",
        "#[cfg(any())]",
    ] {
        let changed = source.replacen("#[kani::proof]", &format!("{attribute}\n#[kani::proof]"), 1);
        assert!(
            matches!(validate_harnesses(&changed), Err(ProofError::Harnesses)),
            "{attribute}"
        );
    }
}

#[test]
fn a_repeated_condition_cannot_replace_the_other_branch_of_a_claim() {
    let source = include_str!("../../crates/core/src/proofs.rs");
    let goal = "kani::cover!(!answered);";
    assert!(source.contains(goal));
    for duplicate in [
        "kani::cover!(answered);",
        "kani::cover!((answered));",
        "kani::cover!(answered, \"different description\");",
    ] {
        let changed = source.replacen(goal, duplicate, 1);
        assert!(
            matches!(validate_harnesses(&changed), Err(ProofError::Harnesses)),
            "{duplicate}"
        );
    }
}

#[test]
fn a_boolean_literal_is_not_a_reachability_condition() {
    let source = include_str!("../../crates/core/src/proofs.rs");
    let goal = "kani::cover!(!answered);";
    assert!(source.contains(goal));
    for literal in [
        "true",
        "(false)",
        "!false",
        "((true)), \"always available\"",
    ] {
        let changed = source.replacen(goal, &format!("kani::cover!({literal});"), 1);
        assert!(
            matches!(validate_harnesses(&changed), Err(ProofError::Harnesses)),
            "{literal}"
        );
    }
}

#[test]
fn dropping_one_terminal_cover_fails_before_the_verifier_starts() {
    let source = include_str!("../../crates/core/src/proofs.rs");
    let reduced = source.replacen("kani::cover!(transition_mode);", "", 1);
    assert_ne!(reduced, source);
    assert!(matches!(
        validate_harnesses(&reduced),
        Err(ProofError::Harnesses)
    ));
}

#[test]
fn the_actual_core_harnesses_declare_bounds_assertions_and_cover_goals() -> Result<(), ProofError> {
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/core/src/proofs.rs"),
    )?;
    validate_harnesses(&source)?;
    for rejected in [source.replace("#[kani::unwind(12)]", ""), source.replace("#[kani::proof]", ""), source.replace("kani::cover!", "ignored_cover!"), format!("{source}\nfn excluded() {{ kani::assume(false); }}"), format!("{source}\n#[kani::proof]\n#[kani::unwind(12)]\nfn unexpected() {{ assert!(true); kani::cover!(true); }}")] {
        assert!(validate_harnesses(&rejected).is_err());
    }
    Ok(())
}

#[test]
fn the_proof_manifest_must_compile_the_dependency_free_production_core() -> Result<(), ProofError> {
    let manifest = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/core/proofs/Cargo.toml"),
    )?;
    validate_manifest(&manifest)?;
    for rejected in [
        manifest.replace("../src/lib.rs", "../src/model.rs"),
        manifest.replace("rusterisk_core", "proof_model"),
        format!("{manifest}\n[dependencies]\nmodel = \"1\"\n"),
        format!("{manifest}\n[build-dependencies]\nmodel = \"1\"\n"),
        format!("{manifest}\n[dev-dependencies]\nmodel = \"1\"\n"),
        format!("{manifest}\n[target.'cfg(kani)'.dependencies]\nmodel = \"1\"\n"),
        format!("{manifest}\n[package.metadata.kani.flags]\nno-default-checks = true\n"),
        format!("{manifest}\n[workspace.metadata.kani.flags]\nno-default-checks = true\n"),
        manifest.replace("[package]", "[package]\nbuild = \"../src/custom.rs\""),
        manifest.replace("[lib]", "[lib]\nproc-macro = true"),
    ] {
        assert!(validate_manifest(&rejected).is_err());
    }
    Ok(())
}
