use crate::{process::ProcessError, reference::Step};
use serde::Deserialize;
use std::time::Duration;
mod capture;
mod conditions;
mod runner;
pub use capture::CapturedCoreProofs;
#[cfg(all(test, unix))]
pub(crate) use runner::artifact_fixture;
pub use runner::{execute, plan, CoreProofOutcome, Execution};
#[cfg(unix)]
pub(crate) use runner::{read_retained, verify_retained, CommandMode};

pub const HARNESS_COVERS: &[(&str, usize)] = &[
    ("proofs::terminal_release_is_absorbing", 10),
    ("proofs::connection_claims_are_exclusive", 2),
    (
        "proofs::failed_transfers_restore_only_the_original_live_pair",
        5,
    ),
    ("proofs::bridge_membership_is_exclusive", 1),
    ("proofs::cancellation_releases_every_media_slot", 1),
    ("proofs::media_tokens_do_not_cross_generations", 2),
    ("proofs::transfer_completion_is_absorbing", 7),
    ("proofs::transfer_observations_stay_in_their_generation", 7),
    ("proofs::transfer_detachment_preserves_live_calls", 2),
    (
        "proofs::attended_handoff_preserves_calls_and_bridge_ownership",
        4,
    ),
    (
        "proofs::attended_progress_stays_in_the_current_generation",
        6,
    ),
    ("proofs::attended_completion_is_absorbing", 4),
    (
        "proofs::owned_pair_departures_stay_with_the_current_bridge_and_generations",
        7,
    ),
    ("proofs::owned_pair_release_is_absorbing", 4),
    (
        "proofs::settings_references_preserve_their_generation_until_release",
        2,
    ),
    (
        "proofs::settings_candidates_cannot_cross_domains_or_replace_later_candidates",
        1,
    ),
    (
        "proofs::settings_foreign_references_leave_both_domains_unchanged",
        1,
    ),
    (
        "proofs::settings_reference_count_boundaries_preserve_publication",
        2,
    ),
    (
        "proofs::destination_waits_expire_at_their_reported_deadline",
        3,
    ),
    ("proofs::dial_forks_change_only_at_their_wake", 2),
    (
        "proofs::a_destination_decision_absorbs_every_later_event",
        3,
    ),
    (
        "proofs::a_queued_fallback_survives_reconnects_until_dispatch_or_cancellation",
        6,
    ),
    ("proofs::media_release_follows_every_teardown_step", 2),
    ("proofs::a_call_generation_releases_its_slot_once", 1),
    (
        "proofs::calls::every_call_operation_preserves_the_lifecycle_invariant",
        14,
    ),
    ("proofs::digit_sequences_change_only_at_their_wake", 3),
    (
        "proofs::digits::admission_requires_every_key_in_a_full_command",
        5,
    ),
    (
        "proofs::digits::every_key_position_obeys_the_send_deadline_and_final_pause",
        6,
    ),
    (
        "proofs::digits::a_drained_outbox_issues_each_token_once_until_exhaustion",
        9,
    ),
    (
        "proofs::settings::a_full_table_commits_only_into_the_slot_that_lost_its_last_reference",
        4,
    ),
    (
        "proofs::settings::unpublished_settings_never_replace_the_current_generation",
        4,
    ),
    (
        "proofs::settings::a_retained_generation_survives_publication_from_any_settings_slot",
        4,
    ),
    (
        "proofs::settings::lookup_matches_domain_slot_and_generation_at_full_capacity",
        6,
    ),
    (
        "proofs::settings::cancelled_reloads_never_reuse_a_generation_at_the_counter_limit",
        9,
    ),
    (
        "proofs::slots::released_slots_ignore_duplicate_media_and_teardown_notices",
        3,
    ),
    (
        "proofs::slots::acknowledgement_records_the_released_generation_and_preserves_other_slots",
        4,
    ),
    (
        "proofs::slots::completed_cleanup_places_only_the_live_generation_in_media_wait",
        3,
    ),
    (
        "proofs::slots::a_completed_teardown_requires_the_matching_ending_slot",
        4,
    ),
    (
        "proofs::slots::media_acknowledgement_allows_only_a_newer_generation_in_the_same_slot",
        4,
    ),
    (
        "proofs::slots::competing_teardowns_do_not_remove_a_different_generation",
        4,
    ),
    (
        "proofs::slots::admission_is_exclusive_in_each_of_the_sixty_four_slots",
        4,
    ),
    (
        "proofs::slots::a_media_release_preserves_a_live_call_in_any_other_slot",
        9,
    ),
    (
        "proofs::slots::overlapping_teardowns_wait_for_their_own_media_before_reuse",
        9,
    ),
    (
        "proofs::digits::stale_tone_completions_never_free_a_reused_slot",
        3,
    ),
    (
        "proofs::media::recording_is_exclusive_during_playback_until_it_finishes",
        3,
    ),
    ("proofs::media::only_the_earliest_playback_is_ready_across_all_eight_slots", 9),
    ("proofs::media::a_media_reservation_requires_space_and_a_fresh_sequence", 8),
    ("proofs::media::a_media_start_changes_only_the_eligible_task", 10),
    ("proofs::media::only_a_started_task_can_be_paused_or_resumed", 10),
    ("proofs::media::completion_and_cancellation_release_each_media_slot_once", 9),
    (
        "proofs::media::slot_reuse_cannot_move_new_playback_ahead_of_the_queue",
        3,
    ),
    ("proofs::stale_media_notices_preserve_the_reused_slot", 1),
    (
        "proofs::digits::tone_completions_require_both_the_call_generation_and_sequence",
        5,
    ),
    (
        "proofs::recording::resume_starts_a_fresh_sample_interval_after_any_nonempty_pause",
        4,
    ),
    (
        "proofs::digits::recording_stop_keys_accept_only_the_configured_events",
        3,
    ),
    (
        "proofs::progress::accepted_answered_and_connected_are_independent_until_completion",
        5,
    ),
    ("proofs::digits::clock_overflow_never_consumes_a_tone", 4),
    (
        "proofs::digits::every_requested_key_must_be_supported_before_admission",
        5,
    ),
    (
        "proofs::recording::frame_boundaries_preserve_silent_samples_until_expiry",
        4,
    ),
    (
        "proofs::recording::paused_input_never_increases_the_recorded_trim",
        5,
    ),
    (
        "proofs::wake::every_wake_merge_preserves_the_first_due_event",
        4,
    ),
    (
        "proofs::recording::splitting_active_time_preserves_the_recording_clock",
        4,
    ),
    (
        "proofs::digits::dtmf_events_and_symbols_match_the_telephone_event_table",
        5,
    ),
    (
        "proofs::recording::resumed_silence_starts_at_the_first_active_interval",
        4,
    ),
    (
        "proofs::recording::only_active_time_counts_toward_the_recording_limit",
        4,
    ),
    (
        "proofs::recording::recording_results_follow_admission_and_the_first_stop",
        25,
    ),
    (
        "proofs::recording::pausing_and_muting_preserve_each_other",
        4,
    ),
    (
        "proofs::calls::a_media_notification_cannot_claim_or_answer_a_call",
        4,
    ),
    (
        "proofs::calls::only_the_current_bridge_can_detach_a_live_call",
        4,
    ),
    ("proofs::calls::connected_media_requires_two_live_phones_on_the_requested_bridge", 10),
    ("proofs::calls::app_handoffs_preserve_the_first_channel_and_media_setting", 14),
    ("proofs::calls::hold_and_resume_retain_media_permissions", 4),
    (
        "proofs::calls::audio_control_changes_only_the_requested_directions",
        4,
    ),
    (
        "proofs::calls::signaling_preserves_the_lifecycle_and_releases_once",
        6,
    ),
    (
        "proofs::audio::media_never_bypasses_local_or_peer_restrictions",
        6,
    ),
    (
        "proofs::dial_capacity_and_clock_determine_initial_ownership",
        5,
    ),
    ("proofs::dial_replies_cannot_cross_calls_or_destinations", 4),
    (
        "proofs::dial_steps_decide_once_and_release_exactly_the_other_phones",
        9,
    ),
    (
        "proofs::branch_failures_have_an_order_independent_outcome",
        2,
    ),
    (
        "proofs::restored_calls_ignore_retired_bridges_after_a_second_transfer",
        6,
    ),
    (
        "proofs::origination::only_fresh_or_matching_deferred_requests_can_dial",
        9,
    ),
    (
        "proofs::origination::dispatch_requires_a_live_permit_for_the_same_app_call_and_request",
        16,
    ),
    (
        "proofs::forwarding::forwarding_requires_slots_and_invitation_room_before_one_deadline",
        14,
    ),
    (
        "proofs::forwarding::a_late_app_choice_cannot_replace_a_waiting_group_or_extend_its_deadline",
        10,
    ),
    (
        "proofs::forwarding::fallback_dispatch_keeps_the_first_due_time_and_runs_at_most_once",
        13,
    ),
    (
        "proofs::forwarding::a_closed_stream_wakes_all_pending_offers_without_repeating_dispatch",
        10,
    ),
    (
        "proofs::forwarding::only_a_matching_stream_closure_can_queue_a_pending_offer_once",
        11,
    ),
    (
        "proofs::transfer::failed_transfers_keep_audio_controls_through_resume",
        10,
    ),
    (
        "proofs::digits::rejected_commands_preserve_pending_tones_and_the_next_token",
        8,
    ),
    (
        "proofs::digits::the_first_tone_waits_for_its_deadline_without_wrapping",
        10,
    ),
    (
        "proofs::origination::reordered_reservations_cannot_place_the_same_call_twice",
        12,
    ),
    (
        "proofs::forwarding::crossed_answers_keep_the_first_winner_until_hangup",
        11,
    ),
    (
        "proofs::transfer::a_transfer_requires_the_same_answered_pair_as_the_bridge",
        9,
    ),
    (
        "proofs::transfer::retired_legs_cannot_end_an_attended_handoff",
        10,
    ),
    (
        "proofs::forwarding::two_failed_phones_advance_once_unless_the_caller_hangs_up",
        11,
    ),
    (
        "proofs::transfer::transfer_admission_and_reports_distinguish_refusal_from_failure",
        14,
    ),
    (
        "proofs::transfer::a_refresh_preserves_known_progress_only_within_the_live_interval",
        12,
    ),
    (
        "proofs::transfer::queued_ringing_yields_to_expiry_and_final_results",
        14,
    ),
    (
        "proofs::audio::answers_obey_the_unicast_direction_rules_and_local_mute",
        16,
    ),
    (
        "proofs::audio::peer_reoffers_preserve_local_limits_and_allow_resume",
        12,
    ),
    (
        "proofs::calls::only_a_first_alert_rings_and_cancellation_waits_for_progress",
        16,
    ),
    (
        "proofs::transfer::a_pending_transfer_distinguishes_trying_from_the_final_reply_deadline",
        10,
    ),
    (
        "proofs::recording::only_nonempty_voice_resets_a_live_silence_interval",
        11,
    ),
];

pub const HARNESSES: [&str; HARNESS_COVERS.len()] = {
    let mut names = [""; HARNESS_COVERS.len()];
    let mut index = 0;
    while index < names.len() {
        names[index] = HARNESS_COVERS[index].0;
        index += 1;
    }
    names
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofSuite {
    Ownership,
    Tones,
    Slots,
    Media,
    Phone,
}

impl ProofSuite {
    pub const ALL: [Self; 5] = [
        Self::Ownership,
        Self::Tones,
        Self::Slots,
        Self::Media,
        Self::Phone,
    ];

    pub const fn harnesses(self) -> &'static [&'static str] {
        let (ownership, rest) = HARNESSES.split_at(25);
        let (tones, rest) = rest.split_at(4);
        let (slots, rest) = rest.split_at(15);
        let (media, phone) = rest.split_at(7);
        match self {
            Self::Ownership => ownership,
            Self::Tones => tones,
            Self::Slots => slots,
            Self::Media => media,
            Self::Phone => phone,
        }
    }

    pub const fn directory(self) -> &'static str {
        match self {
            Self::Ownership => "ownership",
            Self::Tones => "tones",
            Self::Slots => "slots",
            Self::Media => "media",
            Self::Phone => "phone",
        }
    }

    pub(crate) const fn workers(self) -> u8 {
        match self {
            Self::Ownership | Self::Phone => 2,
            Self::Tones | Self::Slots | Self::Media => 1,
        }
    }

    pub(crate) const fn solver(self) -> Solver {
        match self {
            Self::Ownership | Self::Tones | Self::Media | Self::Phone => Solver::Kissat,
            Self::Slots => Solver::Minisat,
        }
    }

    pub fn validate(self, bytes: &[u8]) -> Result<(), ProofError> {
        validate_selected(bytes, self.harnesses()).map(drop)
    }
}

fn cover_count(name: &str) -> Option<usize> {
    HARNESS_COVERS
        .iter()
        .find_map(|&(harness, count)| (harness == name).then_some(count))
}

#[derive(Clone, Copy, Deserialize, serde::Serialize, PartialOrd, Ord, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Solver {
    Kissat,
    Minisat,
}

impl Solver {
    const fn argument(self) -> &'static str {
        match self {
            Self::Kissat => "--solver=kissat",
            Self::Minisat => "--solver=minisat",
        }
    }

    const fn version(self) -> Option<&'static str> {
        match self {
            Self::Kissat => Some("4.0.1"),
            Self::Minisat => None,
        }
    }
}

pub(crate) const SCRATCH_MOUNT: &str = "type=volume,target=/tmp";
pub(crate) const RESULTS_BYTE_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    package: toml::Table,
    lib: Library,
    workspace: toml::Table,
    #[serde(rename = "lints")]
    _lints: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Library {
    name: String,
    path: String,
}

pub fn validate_manifest(source: &str) -> Result<(), ProofError> {
    let manifest: Manifest = toml::from_str(source).map_err(|_| ProofError::Plan)?;
    if manifest.lib.name != "rusterisk_core"
        || manifest.lib.path != "../src/lib.rs"
        || !manifest.workspace.is_empty()
        || manifest.package.contains_key("build")
        || manifest.package.contains_key("metadata")
    {
        return Err(ProofError::Plan);
    }
    Ok(())
}

#[derive(Debug)]
pub enum ProofError {
    Plan,
    Results,
    ReportTooLarge(u64),
    MissingAssertion(String),
    AssertionMismatch {
        harness: String,
        line: usize,
        column: usize,
    },
    CoverMismatch {
        harness: String,
        check: usize,
        line: u32,
        column: u32,
    },
    UnreachedCover {
        harness: String,
        check: usize,
        line: Option<u32>,
    },
    Harnesses,
    ProductionKani {
        file: String,
        line: usize,
        column: usize,
    },
    Syntax(syn::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    Process(ProcessError),
    Cleanup {
        operation: String,
        cleanup: ProcessError,
    },
    SourceChanged,
    FollowUp {
        operation: String,
        context: &'static str,
        follow_up: String,
    },
}

impl std::fmt::Display for ProofError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plan => formatter.write_str("invalid bounded core proof plan"),
            Self::Results => formatter.write_str(
                "core proofs require complete Kani 0.68.0 and CBMC 6.11.0 results with the assigned solvers and reachable contracts",
            ),
            Self::MissingAssertion(harness) => write!(formatter, "{harness} requires a successful assert!(condition) in the proof function"),
            Self::AssertionMismatch { harness, line, column } => write!(
                formatter,
                "Kani results and {harness} disagree on the assertion at line {line}, column {column}"
            ),
            Self::CoverMismatch { harness, check, line, column } => write!(
                formatter,
                "Kani cover check {check} in {harness} differs from the source at line {line}, column {column}"
            ),
            Self::ReportTooLarge(bytes) => write!(formatter, "Kani exported {bytes} bytes and the report limit is {RESULTS_BYTE_LIMIT} bytes"),
            Self::UnreachedCover { harness, check, line } => {
                write!(formatter, "Kani did not reach cover check {check} in {harness}")?;
                if let Some(line) = line {
                    write!(formatter, " on line {line}")?;
                }
                Ok(())
            }
            Self::Harnesses => formatter.write_str("core harnesses require the declared scope, explicit bounds, assertions, and cover goals"),
            Self::ProductionKani { file, line, column } => write!(
                formatter,
                "{file}:{line}:{column}: unsupported use of `kani` in the production core"
            ),
            Self::Syntax(error) => error.fmt(formatter),
            Self::Io(error) => error.fmt(formatter),
            Self::Json(error) => error.fmt(formatter),
            Self::Process(error) => error.fmt(formatter),
            Self::Cleanup { operation, cleanup } => {
                write!(formatter, "{operation}; proof cleanup failed: {cleanup}")
            }
            Self::SourceChanged => formatter.write_str("captured core proof inputs changed"),
            Self::FollowUp { operation, context, follow_up } => write!(formatter,"{operation}; {context}: {follow_up}"),
        }
    }
}
impl std::error::Error for ProofError {}
impl From<std::io::Error> for ProofError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<ProcessError> for ProofError {
    fn from(error: ProcessError) -> Self {
        Self::Process(error)
    }
}

pub struct CoreProofPlan {
    name: String,
    source: String,
    results: String,
    image: crate::reference::ImageIdentity,
}

impl CoreProofPlan {
    pub fn image(&self) -> &str {
        self.image.as_str()
    }

    pub fn new(
        identity: &str,
        source: &str,
        results: &str,
        image: &str,
    ) -> Result<Self, ProofError> {
        let image = crate::reference::ImageIdentity::parse(image).ok_or(ProofError::Plan)?;
        if identity.is_empty()
            || identity.len() > 64
            || identity.starts_with('-')
            || !identity
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || [source, results].iter().any(|path| {
                path.is_empty() || path.len() > 4096 || path.contains([',', '\r', '\n', '\0'])
            })
        {
            return Err(ProofError::Plan);
        }
        Ok(Self {
            name: format!("rusterisk-core-proofs-{identity}"),
            source: source.into(),
            results: results.into(),
            image,
        })
    }

    const TOTAL: Duration = Duration::from_secs(900);
    const RUN_SECONDS: u64 = 510;
    const STOP_SECONDS: u64 = 20;

    pub fn step(&self, suite: ProofSuite) -> Step {
        self.timed_step(suite, Self::RUN_SECONDS)
    }

    fn step_after(&self, suite: ProofSuite, elapsed: Duration) -> Result<Step, ProofError> {
        let seconds = Self::TOTAL
            .saturating_sub(elapsed)
            .as_secs()
            .min(Self::RUN_SECONDS);
        if seconds <= Self::STOP_SECONDS {
            return Err(ProofError::Process(ProcessError::Timeout));
        }
        Ok(self.timed_step(suite, seconds))
    }

    fn timed_step(&self, suite: ProofSuite, seconds: u64) -> Step {
        let results = format!("{}/{}", self.results, suite.directory());
        let mut arguments: Vec<String> = [
            "run",
            "--rm",
            "--pull=never",
            "--name",
            &self.name,
            "--cpus=2",
            "--memory=2g",
            "--memory-swap=2g",
            "--pids-limit=256",
            "--network=none",
            "--read-only",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--ulimit",
            "fsize=134217728:134217728",
            "--mount",
            SCRATCH_MOUNT,
            "--mount",
            &format!("type=bind,source={},target=/project,readonly", self.source),
            "--mount",
            &format!("type=bind,source={results},target=/results"),
            "--workdir=/tmp",
            "--env=TMPDIR=/tmp",
            "--env=CARGO_HOME=/tmp/cargo",
            "--env=CARGO_BUILD_JOBS=1",
            "--env=CARGO_NET_OFFLINE=true",
            "--entrypoint=/usr/bin/timeout",
            self.image.as_str(),
            "--signal=TERM",
            "--kill-after=10s",
            &format!("{}s", seconds - Self::STOP_SECONDS),
            "cargo",
            "kani",
            "--manifest-path",
            "/project/proofs/Cargo.toml",
            "--lib",
            "--target-dir=/tmp/target",
            "-Z",
            "unstable-options",
            &format!("--jobs={}", suite.workers()),
            "--harness-timeout=120s",
            suite.solver().argument(),
            "--output-format=terse",
            "--export-json=/results/kani.json",
            "--exact",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        for &name in suite.harnesses() {
            arguments.push("--harness".into());
            arguments.push(name.into());
        }
        Step {
            arguments,
            budget: Duration::from_secs(seconds),
        }
    }

    pub fn cleanup(&self) -> Step {
        Step {
            arguments: ["rm", "--force", "--volumes", &self.name]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            budget: Duration::from_secs(30),
        }
    }
}

#[derive(Deserialize)]
struct Export {
    metadata: Metadata,
    tools: Tools,
    cbmc: Vec<CbmcHarness>,
    error_details: Vec<HarnessErrors>,
    property_details: Vec<HarnessProperties>,
    verification_results: Verification,
}
#[derive(Deserialize)]
struct Tools {
    kani: String,
    rustc: String,
    cbmc: String,
    solvers: Vec<SolverVersion>,
}
#[derive(Deserialize)]
struct SolverVersion {
    name: Solver,
    #[serde(deserialize_with = "Option::deserialize")]
    version: Option<String>,
}
#[derive(Deserialize)]
struct CbmcMetadata {
    version: String,
}
#[derive(Deserialize)]
struct CbmcHarness {
    harness_id: String,
    cbmc_metadata: CbmcMetadata,
    configuration: CbmcConfiguration,
}
#[derive(Deserialize)]
struct HarnessProperties {
    harness_id: String,
    property_details: PropertyCounts,
}
#[derive(Default, Deserialize, PartialEq, Eq)]
struct PropertyCounts {
    total_properties: usize,
    passed: usize,
    failed: usize,
    unreachable: usize,
    undetermined: usize,
    solver_error: usize,
    satisfied: usize,
    unsatisfiable: usize,
    covered: usize,
    uncovered: usize,
}
#[derive(Deserialize)]
struct HarnessErrors {
    harness_id: String,
    has_errors: bool,
}
#[derive(Deserialize)]
struct CbmcConfiguration {
    solver: Solver,
}
#[derive(Deserialize)]
struct Metadata {
    version: String,
    kani_version: String,
}
#[derive(Deserialize)]
struct Verification {
    summary: Summary,
    results: Vec<HarnessResult>,
}
#[derive(Deserialize)]
struct Summary {
    total_harnesses: usize,
    executed: usize,
    successful: usize,
    failed: usize,
    status: String,
}
#[derive(Deserialize)]
struct HarnessResult {
    harness_id: String,
    status: HarnessStatus,
    checks: Vec<Check>,
}
#[derive(Deserialize, PartialEq, Eq)]
enum HarnessStatus {
    Success,
    Failure,
}
#[derive(Deserialize)]
struct Check {
    id: usize,
    status: CheckStatus,
    category: String,
    description: Option<String>,
    function: Option<String>,
    location: Option<CheckLocation>,
}

impl Check {
    fn reports_condition(&self, harness: &str, file: &str) -> bool {
        self.category == "assertion"
            && self.status == CheckStatus::Success
            && self.function.as_deref() == Some(harness)
            && self
                .location
                .as_ref()
                .is_some_and(|location| location.file == file && location.position().is_ok())
            && self
                .description
                .as_deref()
                .and_then(|text| text.strip_prefix("assertion failed: "))
                .and_then(|condition| syn::parse_str::<syn::Expr>(condition).ok())
                .is_some_and(|condition| nonliteral(&condition))
    }
}

#[derive(Deserialize)]
struct CheckLocation {
    file: String,
    line: String,
    column: String,
}

impl CheckLocation {
    fn position(&self) -> Result<(std::num::NonZeroU32, std::num::NonZeroU32), ProofError> {
        let number = |value: &str| value.parse().map_err(|_| ProofError::Results);
        Ok((number(&self.line)?, number(&self.column)?))
    }
}
#[derive(Deserialize, PartialEq, Eq)]
enum CheckStatus {
    Success,
    Failure,
    Unreachable,
    Undetermined,
    Unknown,
    Error,
    Satisfied,
    Unsatisfiable,
    Covered,
    Uncovered,
}

fn validate_size(bytes: u64) -> Result<(), ProofError> {
    if bytes > RESULTS_BYTE_LIMIT as u64 {
        return Err(ProofError::ReportTooLarge(bytes));
    }
    Ok(())
}

pub fn validate_results(bytes: &[u8]) -> Result<(), ProofError> {
    validate_selected(bytes, &HARNESSES).map(drop)
}

fn validate_selected(bytes: &[u8], selected: &[&str]) -> Result<Vec<HarnessResult>, ProofError> {
    validate_size(bytes.len() as u64)?;
    let export: Export = serde_json::from_slice(bytes).map_err(ProofError::Json)?;
    let verification = export.verification_results;
    let summary = verification.summary;
    if export.metadata.version != "1.0"
        || export.metadata.kani_version != "0.68.0"
        || export.tools.kani != "0.68.0"
        || export.tools.rustc != "rustc 1.100.0-nightly (8925ea358 2026-08-20)"
        || !matches!(
            export.tools.cbmc.as_str(),
            "6.11.0" | "6.11.0 (cbmc-6.11.0)"
        )
        || summary.status != "completed"
        || summary.total_harnesses != selected.len()
        || summary.executed != selected.len()
        || summary.successful != selected.len()
        || summary.failed != 0
        || verification.results.len() != selected.len()
        || export.cbmc.len() != selected.len()
        || export.error_details.len() != selected.len()
        || export.property_details.len() != selected.len()
    {
        return Err(ProofError::Results);
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut solvers = std::collections::BTreeSet::new();
    for configured in export.cbmc {
        let name = configured.harness_id.as_str();
        let solver = configured.configuration.solver;
        if configured.cbmc_metadata.version != "6.11.0"
            || !selected.contains(&name)
            || !ProofSuite::ALL
                .into_iter()
                .any(|suite| suite.solver() == solver && suite.harnesses().contains(&name))
            || !seen.insert(configured.harness_id)
        {
            return Err(ProofError::Results);
        }
        solvers.insert(solver);
    }
    for solver in export.tools.solvers {
        if !solvers.remove(&solver.name) || solver.version.as_deref() != solver.name.version() {
            return Err(ProofError::Results);
        }
    }
    if !solvers.is_empty() {
        return Err(ProofError::Results);
    }
    for errors in export.error_details {
        if errors.has_errors || !seen.remove(&errors.harness_id) {
            return Err(ProofError::Results);
        }
    }
    let mut properties = std::collections::BTreeMap::new();
    for detail in export.property_details {
        if properties
            .insert(detail.harness_id, detail.property_details)
            .is_some()
        {
            return Err(ProofError::Results);
        }
    }
    for result in &verification.results {
        let expected = cover_count(&result.harness_id).ok_or(ProofError::Results)?;
        if !selected.contains(&result.harness_id.as_str())
            || result.status != HarnessStatus::Success
            || result.checks.is_empty()
            || result.checks.len() > 65536
        {
            return Err(ProofError::Results);
        }
        let mut actual = PropertyCounts {
            total_properties: result.checks.len(),
            ..PropertyCounts::default()
        };
        let mut assertions = std::collections::BTreeSet::new();
        let file = conditions::harness_file(&result.harness_id)?;
        let mut covered = std::collections::BTreeSet::new();
        for (index, check) in result.checks.iter().enumerate() {
            if check.id != index + 1 {
                return Err(ProofError::Results);
            }
            if check.category == "cover"
                && matches!(
                    check.status,
                    CheckStatus::Unsatisfiable | CheckStatus::Uncovered | CheckStatus::Unreachable
                )
            {
                return Err(ProofError::UnreachedCover {
                    harness: result.harness_id.clone(),
                    check: check.id,
                    line: check
                        .location
                        .as_ref()
                        .and_then(|location| location.line.parse().ok()),
                });
            }
            if (check.category == "cover")
                != matches!(check.status, CheckStatus::Satisfied | CheckStatus::Covered)
            {
                return Err(ProofError::Results);
            }
            match check.status {
                CheckStatus::Success => actual.passed += 1,
                CheckStatus::Unreachable => actual.unreachable += 1,
                CheckStatus::Satisfied => actual.satisfied += 1,
                CheckStatus::Covered => actual.covered += 1,
                CheckStatus::Failure
                | CheckStatus::Undetermined
                | CheckStatus::Unknown
                | CheckStatus::Error
                | CheckStatus::Unsatisfiable
                | CheckStatus::Uncovered => return Err(ProofError::Results),
            }
            if check.reports_condition(&result.harness_id, &file) {
                let source = check.location.as_ref().ok_or(ProofError::Results)?;
                if !assertions.insert(source.position()?) {
                    return Err(ProofError::Results);
                }
            }
            if check.category == "cover" {
                let source = check.location.as_ref().ok_or(ProofError::Results)?;
                if check.function.as_deref() != Some(result.harness_id.as_str())
                    || source.file != file
                    || !covered.insert(source.position()?)
                {
                    return Err(ProofError::Results);
                }
            }
        }
        if assertions.is_empty() {
            return Err(ProofError::MissingAssertion(result.harness_id.clone()));
        }
        if covered.is_empty()
            || covered.len() != expected
            || properties.remove(&result.harness_id) != Some(actual)
        {
            return Err(ProofError::Results);
        }
    }
    Ok(verification.results)
}

fn kani_attribute(attribute: &syn::Attribute, name: &str) -> bool {
    attribute.path().segments.len() == 2
        && attribute.path().segments[0].ident == "kani"
        && attribute.path().segments[1].ident == name
}

#[derive(Default)]
struct HarnessBody {
    covers: Vec<syn::Expr>,
    contract: conditions::Contract,
    forbidden: bool,
}

fn macro_arguments(
    value: &syn::Macro,
) -> Option<syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>> {
    use syn::parse::Parser;
    syn::punctuated::Punctuated::parse_terminated
        .parse2(value.tokens.clone())
        .ok()
}

fn cover_condition(value: &syn::Macro) -> Option<syn::Expr> {
    Some(ungrouped(macro_arguments(value)?.first()?).clone())
}

fn checks_a_value(value: &syn::Macro) -> bool {
    value.path.is_ident("assert")
        && macro_arguments(value).is_some_and(|arguments| {
            arguments.len() == 1 && arguments.first().is_some_and(nonliteral)
        })
}

fn nonliteral(condition: &syn::Expr) -> bool {
    !matches!(ungrouped(condition), syn::Expr::Lit(_)) && !boolean_literal(condition)
}

fn ungrouped(mut condition: &syn::Expr) -> &syn::Expr {
    loop {
        if let syn::Expr::Paren(inner) = condition {
            condition = &inner.expr;
        } else if let syn::Expr::Group(inner) = condition {
            condition = &inner.expr;
        } else {
            return condition;
        }
    }
}

fn boolean_literal(condition: &syn::Expr) -> bool {
    let mut value = ungrouped(condition);
    while let syn::Expr::Unary(inner) = value {
        if !matches!(inner.op, syn::UnOp::Not(_)) {
            return false;
        }
        value = ungrouped(&inner.expr);
    }
    matches!(value, syn::Expr::Lit(literal) if matches!(literal.lit, syn::Lit::Bool(_)))
}

fn forbidden_proof_ident(ident: &syn::Ident) -> bool {
    let name = ident.to_string();
    matches!(
        name.strip_prefix("r#").unwrap_or(&name),
        "assume" | "stub" | "stub_verified" | "should_panic"
    )
}

fn forbidden_proof_tokens(tokens: proc_macro2::TokenStream) -> bool {
    use proc_macro2::TokenTree;
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => forbidden_proof_ident(&ident),
        TokenTree::Group(group) => forbidden_proof_tokens(group.stream()),
        TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}

impl<'ast> syn::visit::Visit<'ast> for HarnessBody {
    fn visit_ident(&mut self, ident: &'ast syn::Ident) {
        self.forbidden |= forbidden_proof_ident(ident);
    }

    fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
        self.forbidden |= attribute.path().is_ident("cfg") || attribute.path().is_ident("cfg_attr");
        syn::visit::visit_attribute(self, attribute);
    }

    fn visit_item_mod(&mut self, _: &'ast syn::ItemMod) {
        self.forbidden = true;
    }

    fn visit_macro(&mut self, value: &'ast syn::Macro) {
        if checks_a_value(value) {
            self.contract
                .assertions
                .push(conditions::Condition::from_macro(value));
        }
        if value.path.segments.len() == 2
            && value.path.segments[0].ident == "kani"
            && value.path.segments[1].ident == "cover"
        {
            match cover_condition(value) {
                Some(condition)
                    if !boolean_literal(&condition) && !self.covers.contains(&condition) =>
                {
                    self.covers.push(condition);
                    self.contract
                        .covers
                        .push(conditions::Condition::from_macro(value));
                }
                _ => self.forbidden = true,
            }
        }
        self.forbidden |= forbidden_proof_tokens(value.tokens.clone());
        syn::visit::visit_macro(self, value);
    }
}

pub fn validate_harnesses<S: AsRef<str>>(
    source: &str,
    read: impl Fn(&str) -> Result<S, ProofError>,
) -> Result<(), ProofError> {
    harness_contracts(source, read).map(drop)
}

fn harness_contracts<S: AsRef<str>>(
    source: &str,
    read: impl Fn(&str) -> Result<S, ProofError>,
) -> Result<conditions::Contracts, ProofError> {
    let mut names = conditions::Contracts::new();
    for item in syn::parse_file(source).map_err(ProofError::Syntax)?.items {
        if let syn::Item::Mod(module) = item {
            if !module.attrs.is_empty() || module.content.is_some() {
                return Err(ProofError::Harnesses);
            }
            let name = module.ident.to_string();
            let prefix = format!("proofs::{name}");
            let before = names.len();
            let child = syn::parse_file(read(&name)?.as_ref()).map_err(ProofError::Syntax)?;
            for item in child.items {
                validate_item(&prefix, &item, &mut names)?;
            }
            if names.len() == before {
                return Err(ProofError::Harnesses);
            }
        } else {
            validate_item("proofs", &item, &mut names)?;
        }
    }
    if names.len() != HARNESSES.len() {
        return Err(ProofError::Harnesses);
    }
    Ok(names)
}

fn validate_item(
    prefix: &str,
    item: &syn::Item,
    names: &mut conditions::Contracts,
) -> Result<(), ProofError> {
    use syn::visit::Visit;
    let mut all = HarnessBody::default();
    all.visit_item(item);
    if all.forbidden {
        return Err(ProofError::Harnesses);
    }
    if let syn::Item::Fn(function) = item {
        if !function
            .attrs
            .iter()
            .any(|attribute| kani_attribute(attribute, "proof"))
        {
            return Ok(());
        }
        let name = format!("{prefix}::{}", function.sig.ident);
        let required_bound = match name.as_str() {
            "proofs::settings_references_preserve_their_generation_until_release"
            | "proofs::settings_candidates_cannot_cross_domains_or_replace_later_candidates"
            | "proofs::settings_foreign_references_leave_both_domains_unchanged" => Some(3),
            "proofs::settings_reference_count_boundaries_preserve_publication" => Some(2),
            "proofs::digits::admission_requires_every_key_in_a_full_command"
            | "proofs::digits::every_key_position_obeys_the_send_deadline_and_final_pause" => Some(33),
            "proofs::settings::a_full_table_commits_only_into_the_slot_that_lost_its_last_reference" => Some(66),
            _ => None,
        };
        let mut bounds = function
            .attrs
            .iter()
            .filter(|attribute| kani_attribute(attribute, "unwind"));
        let bounded = bounds
            .next()
            .and_then(|attribute| attribute.parse_args::<syn::LitInt>().ok())
            .and_then(|value| value.base10_parse::<u16>().ok())
            .is_some_and(|bound| {
                required_bound
                    .map_or_else(|| (1..=32).contains(&bound), |expected| bound == expected)
            })
            && bounds.next().is_none();
        let mut body = HarnessBody::default();
        body.visit_block(&function.block);
        if body.contract.assertions.is_empty() {
            return Err(ProofError::MissingAssertion(name));
        }
        if !bounded
            || body.covers.is_empty()
            || Some(body.covers.len()) != cover_count(&name)
            || names.insert(name, body.contract).is_some()
        {
            return Err(ProofError::Harnesses);
        }
    }

    Ok(())
}
