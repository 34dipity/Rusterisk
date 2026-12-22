use super::{AssuranceError, FieldMutation};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Invariant {
    Terminal,
    Connection,
    Destination,
    Fallback,
    FallbackTime,
    FallbackDispatch,
    StreamWake,
    StreamClosure,
    Bridge,
    ConnectedMedia,
    MediaTasks,
    PlaybackOrder,
    MediaTransitions,
    RecordingAdmission,
    RecordingSilence,
    Tone,
    ToneSchedule,
    Origination,
    OriginPermit,
    AppHandoff,
    AppMedia,
    Forwarding,
    Ringing,
    InviteDecisions,
    PeerPermissions,
    TransferAdmission,
    TransferTiming,
    Transfer,
    AttendedTransfer,
    OwnedCallPair,
    CallSlots,
    Settings,
}

impl Invariant {
    const ALL: [Self; 32] = [
        Self::Terminal,
        Self::Connection,
        Self::Destination,
        Self::Fallback,
        Self::FallbackTime,
        Self::FallbackDispatch,
        Self::StreamWake,
        Self::StreamClosure,
        Self::Bridge,
        Self::ConnectedMedia,
        Self::MediaTasks,
        Self::PlaybackOrder,
        Self::MediaTransitions,
        Self::RecordingAdmission,
        Self::RecordingSilence,
        Self::Tone,
        Self::ToneSchedule,
        Self::Origination,
        Self::OriginPermit,
        Self::AppHandoff,
        Self::AppMedia,
        Self::Forwarding,
        Self::Ringing,
        Self::InviteDecisions,
        Self::PeerPermissions,
        Self::TransferAdmission,
        Self::TransferTiming,
        Self::Transfer,
        Self::AttendedTransfer,
        Self::OwnedCallPair,
        Self::CallSlots,
        Self::Settings,
    ];

    fn of(file: &str, function: &str) -> Option<Self> {
        match (file, function) {
            ("src/lib.rs", "Call::apply") => Some(Self::Terminal),
            ("src/lib.rs", "Call::claim_connection") => Some(Self::Connection),
            ("src/destination_wait.rs", "DestinationWait::queue_fallback_if_due") => {
                Some(Self::Fallback)
            }
            ("src/destination_wait.rs", "DestinationWait::fallback_time") => {
                Some(Self::FallbackTime)
            }
            ("src/destination_wait.rs", "DestinationWait::take_fallback") => {
                Some(Self::FallbackDispatch)
            }
            ("src/destination_wait.rs", "DestinationWait::wake_for_stream") => {
                Some(Self::StreamWake)
            }
            ("src/destination_wait.rs", "DestinationWait::queue_for_closed_stream") => {
                Some(Self::StreamClosure)
            }
            (
                "src/destination_wait.rs",
                "DestinationWait::new" | "DestinationWait::wake" | "DestinationWait::observe",
            ) => Some(Self::Destination),
            ("src/lib.rs", "Call::join" | "Call::leave") => Some(Self::Bridge),
            ("src/lib.rs", "Call::shares_connected_bridge") => Some(Self::ConnectedMedia),
            (
                "src/media_tasks.rs",
                "MediaTasks::reserve"
                | "MediaTasks::index"
                | "MediaTasks::cancel"
                | "MediaTasks::finish",
            ) => Some(Self::MediaTasks),
            ("src/media_tasks.rs", "MediaTasks::next_playback") => Some(Self::PlaybackOrder),
            (
                "src/media_tasks.rs",
                "MediaTasks::start" | "MediaTasks::pause" | "MediaTasks::resume",
            ) => Some(Self::MediaTransitions),
            (
                "src/recording_session.rs",
                "RecordingSession::pending"
                | "RecordingSession::ending"
                | "RecordingSession::accepts_refusal"
                | "RecordingSession::admit"
                | "RecordingSession::end"
                | "RecordingSession::release"
                | "RecordingSession::finish",
            ) => Some(Self::RecordingAdmission),
            (
                "src/recording_silence.rs",
                "RecordingSilence::observe"
                | "RecordingTail::observe"
                | "RecordingTail::trim_milliseconds",
            ) => Some(Self::RecordingSilence),
            ("src/recording_silence.rs", function)
                if function.starts_with("SilenceRun<") && function.ends_with(">::observe") =>
            {
                Some(Self::RecordingSilence)
            }
            (
                "src/digit_admission.rs",
                "DtmfOutbox::admit" | "DtmfOutbox::finish" | "DtmfOutbox::cancel",
            ) => Some(Self::Tone),
            (
                "src/digit_sequence.rs",
                "DtmfSequence::new"
                | "DtmfSequence::supported_by"
                | "DtmfSequence::advance"
                | "DtmfSequence::cancel",
            ) => Some(Self::ToneSchedule),
            (
                "src/forward_wait.rs",
                "ForwardWait::new"
                | "ForwardWait::required"
                | "ForwardWait::wake"
                | "ForwardWait::decide",
            ) => Some(Self::Forwarding),
            ("src/call_binding.rs", "CallBinding<K>::media_permitted") => Some(Self::AppMedia),
            ("src/call_binding.rs", "CallBinding<K>::handoff") => Some(Self::AppHandoff),
            ("src/origin_admission.rs", function)
                if function.starts_with("OriginRecord<") && function.ends_with(">::decide") =>
            {
                Some(Self::Origination)
            }
            ("src/origin_admission.rs", function)
                if function.starts_with("OriginPermit<") && function.ends_with(">::resolve") =>
            {
                Some(Self::OriginPermit)
            }
            (
                "src/dial_fork.rs",
                "DialFork::answer" | "DialFork::failed" | "DialFork::tick" | "DialFork::cancel",
            ) => Some(Self::Ringing),
            (
                "src/invite_progress.rs",
                "InviteProgress::update" | "InviteProgress::is_cancelled",
            ) => Some(Self::InviteDecisions),
            (
                "src/peer_media.rs",
                "PeerMediaDirection::reciprocal"
                | "PeerMediaDirection::intersection"
                | "PeerMediaDirection::peer_limit_after_local_answer"
                | "PeerMediaDirection::allows_answer"
                | "PeerMediaDirection::can_send"
                | "PeerMediaDirection::can_receive"
                | "PeerMediaDirection::restrict",
            ) => Some(Self::PeerPermissions),
            (
                "src/transfer_schedule.rs",
                "TransferAdmission::start"
                | "TransferAdmission::wake"
                | "TransferAdmission::status",
            ) => Some(Self::TransferAdmission),
            (
                "src/transfer_schedule.rs",
                "TransferSchedule::start"
                | "TransferSchedule::live"
                | "TransferSchedule::refresh"
                | "TransferSchedule::current"
                | "TransferSchedule::wake"
                | "TransferSchedule::advance",
            ) => Some(Self::TransferTiming),
            (
                "src/transfer.rs",
                "Transfer::begin"
                | "Transfer::finish"
                | "Transfer::recover"
                | "Transfer::participant_ended",
            ) => Some(Self::Transfer),
            (
                "src/attended_transfer.rs",
                "AttendedTransfer::begin"
                | "AttendedTransfer::finish"
                | "AttendedTransfer::participant_ended",
            ) => Some(Self::AttendedTransfer),
            (
                "src/owned_call_pair.rs",
                "OwnedCallPair::new" | "OwnedCallPair::participant_ended" | "OwnedCallPair::retire",
            ) => Some(Self::OwnedCallPair),
            (
                "src/settings_lifetimes.rs",
                "SettingsLifetimes::slot"
                | "SettingsLifetimes::available"
                | "SettingsLifetimes::prepare"
                | "SettingsLifetimes::cancel"
                | "SettingsLifetimes::commit"
                | "SettingsLifetimes::retain"
                | "SettingsLifetimes::retain_unpublished"
                | "SettingsLifetimes::release"
                | "SettingsError::into_reference",
            ) => Some(Self::Settings),
            ("src/call_table.rs", function)
                if function.starts_with("CallTable")
                    && [
                        "::available",
                        "::admit",
                        "::teardown",
                        "::await_media",
                        "::acknowledge",
                    ]
                    .iter()
                    .any(|part| function.ends_with(part))
                    || function.contains("Teardown") && function.ends_with("::next") =>
            {
                Some(Self::CallSlots)
            }
            _ => None,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Terminal => "terminal cleanup",
            Self::Connection => "connection claim",
            Self::Destination => "destination choice",
            Self::Fallback => "queued fallback",
            Self::FallbackTime => "fallback time",
            Self::FallbackDispatch => "fallback dispatch",
            Self::StreamWake => "app stream wake",
            Self::StreamClosure => "app stream closure",
            Self::Bridge => "bridge exclusivity",
            Self::ConnectedMedia => "connected media",
            Self::MediaTasks => "media ownership",
            Self::PlaybackOrder => "playback order",
            Self::MediaTransitions => "media task transitions",
            Self::RecordingAdmission => "recording admission",
            Self::RecordingSilence => "recording silence",
            Self::Tone => "tone ownership",
            Self::ToneSchedule => "tone scheduling",
            Self::Origination => "call retries",
            Self::OriginPermit => "prepared call identity",
            Self::AppHandoff => "app call handoff",
            Self::AppMedia => "app media settings",
            Self::Forwarding => "forwarding admission",
            Self::Ringing => "ringing branches",
            Self::InviteDecisions => "invitation progress",
            Self::PeerPermissions => "media direction",
            Self::TransferAdmission => "transfer request deadlines",
            Self::TransferTiming => "transfer notification timing",
            Self::Transfer => "transfer ownership",
            Self::AttendedTransfer => "attended transfer ownership",
            Self::OwnedCallPair => "paired call ownership",
            Self::CallSlots => "call slot release",
            Self::Settings => "settings ownership",
        }
    }
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
struct Function {
    function_name: String,
}
#[derive(Clone, Deserialize, PartialEq, Eq)]
struct Mutant {
    name: String,
    file: String,
    function: Option<Function>,
    replacement: String,
}

impl Mutant {
    fn invariant(&self) -> Option<Invariant> {
        Invariant::of(&self.file, &self.function.as_ref()?.function_name)
    }
}

pub struct MutationInventory {
    mutants: BTreeMap<String, Mutant>,
}

fn json<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, AssuranceError> {
    if bytes.is_empty() || bytes.len() > 4 * 1024 * 1024 {
        return Err(AssuranceError::Results);
    }
    serde_json::from_slice(bytes).map_err(AssuranceError::Json)
}

pub fn validate_mutation_inventory(bytes: &[u8]) -> Result<MutationInventory, AssuranceError> {
    let values: Vec<Mutant> = json(bytes)?;
    if values.is_empty() {
        return Err(AssuranceError::EmptyMutationInventory);
    }
    if values.len() > 512 {
        return Err(AssuranceError::Inventory);
    }
    let mut mutants = BTreeMap::new();
    let mut covered = BTreeSet::new();
    for mutant in values {
        let invariant = mutant
            .invariant()
            .ok_or_else(|| AssuranceError::UnknownMutationScope {
                file: mutant.file.clone(),
                function: mutant
                    .function
                    .as_ref()
                    .map(|function| function.function_name.clone()),
            })?;
        if mutant.name.is_empty()
            || mutant.name.len() > 2048
            || mutant.replacement.len() > 16384
            || mutants.insert(mutant.name.clone(), mutant).is_some()
        {
            return Err(AssuranceError::Inventory);
        }
        covered.insert(invariant);
    }
    let missing: Vec<&'static str> = Invariant::ALL
        .iter()
        .filter(|invariant| !covered.contains(invariant))
        .map(|invariant| invariant.label())
        .collect();
    if !missing.is_empty() {
        return Err(AssuranceError::MissingMutationScopes(missing));
    }
    for invariant in Invariant::ALL {
        let count = mutants
            .values()
            .filter(|mutant| mutant.invariant() == Some(invariant))
            .count();
        println!("mutation inventory: {}: {count}", invariant.label());
    }
    Ok(MutationInventory { mutants })
}

#[derive(Deserialize)]
struct Lab {
    cargo_mutants_version: String,
    end_time: Option<String>,
    total_mutants: usize,
    missed: usize,
    caught: usize,
    timeout: usize,
    unviable: usize,
    success: usize,
    outcomes: Vec<Outcome>,
}
#[derive(Deserialize)]
struct Outcome {
    scenario: Scenario,
    summary: Summary,
    phase_results: Vec<PhaseResult>,
}
#[derive(Deserialize)]
enum Scenario {
    Baseline,
    Mutant(Mutant),
}
#[derive(Deserialize, PartialEq, Eq)]
enum Summary {
    Success,
    CaughtMutant,
    MissedMutant,
    Unviable,
    Failure,
    Timeout,
}
#[derive(Deserialize)]
struct PhaseResult {
    phase: Phase,
    process_status: Exit,
}
#[derive(Deserialize, PartialEq, Eq)]
enum Phase {
    Check,
    Build,
    Test,
}
#[derive(Deserialize, PartialEq, Eq)]
enum Exit {
    Success,
    Failure(i32),
    Timeout,
    Signalled(i32),
    Other,
}

fn phases(outcome: &Outcome) -> Result<(&Exit, Option<&Exit>), AssuranceError> {
    let mut build = None;
    let mut test = None;
    for phase in &outcome.phase_results {
        if matches!(
            phase.process_status,
            Exit::Timeout | Exit::Other | Exit::Failure(0)
        ) || matches!(phase.process_status, Exit::Signalled(signal) if signal <= 0)
        {
            return Err(AssuranceError::Results);
        }
        match phase.phase {
            Phase::Build if build.is_none() && test.is_none() => {
                build = Some(&phase.process_status)
            }
            Phase::Test if build == Some(&Exit::Success) && test.is_none() => {
                test = Some(&phase.process_status)
            }
            Phase::Check | Phase::Build | Phase::Test => return Err(AssuranceError::Results),
        }
    }
    Ok((build.ok_or(AssuranceError::Results)?, test))
}

pub fn validate_mutation_outcomes(
    bytes: &[u8],
    inventory: &MutationInventory,
) -> Result<(), AssuranceError> {
    validate_mutation_campaign(bytes, inventory, &[])
}

pub(super) fn validate_mutation_campaign(
    bytes: &[u8],
    inventory: &MutationInventory,
    assignments: &[FieldMutation],
) -> Result<(), AssuranceError> {
    let lab: Lab = json(bytes)?;
    println!("mutation summary: {} total; {} caught; {} unviable; {} missed; {} timed out; {} success; {} outcomes; end={}", lab.total_mutants, lab.caught, lab.unviable, lab.missed, lab.timeout, lab.success, lab.outcomes.len(), lab.end_time.as_deref().unwrap_or("missing"));
    if lab.cargo_mutants_version != "27.1.0"
        || !lab.end_time.is_some_and(|time| !time.is_empty())
        || lab.total_mutants != inventory.mutants.len()
        || lab.outcomes.len() != inventory.mutants.len() + 1
        || lab.missed != 0
        || lab.timeout != 0
        || lab.success != 0
        || lab.caught == 0
        || lab.caught + lab.unviable != lab.total_mutants
    {
        return Err(AssuranceError::Results);
    }
    let mut baseline = false;
    let mut seen = BTreeSet::new();
    let mut caught = 0;
    let mut unviable = 0;
    let mut covered = BTreeSet::new();
    for assignment in assignments {
        covered.insert(match assignment {
            FieldMutation::TerminalState => Invariant::Terminal,
            FieldMutation::ConnectionClaim => Invariant::Connection,
        });
    }
    for outcome in lab.outcomes {
        let (build, test) = phases(&outcome)?;
        match &outcome.scenario {
            Scenario::Baseline => {
                if baseline
                    || outcome.summary != Summary::Success
                    || build != &Exit::Success
                    || test != Some(&Exit::Success)
                {
                    return Err(AssuranceError::Results);
                }
                baseline = true;
            }
            Scenario::Mutant(mutant) => {
                if !baseline
                    || inventory.mutants.get(&mutant.name) != Some(mutant)
                    || !seen.insert(mutant.name.clone())
                {
                    return Err(AssuranceError::Results);
                }
                match outcome.summary {
                    Summary::CaughtMutant
                        if build == &Exit::Success
                            && matches!(test, Some(Exit::Failure(code)) if *code != 0) =>
                    {
                        caught += 1;
                        covered.insert(mutant.invariant().ok_or(AssuranceError::Results)?);
                    }
                    Summary::Unviable
                        if matches!(build, Exit::Failure(code) if *code != 0) && test.is_none() =>
                    {
                        unviable += 1
                    }
                    Summary::Success
                    | Summary::CaughtMutant
                    | Summary::MissedMutant
                    | Summary::Unviable
                    | Summary::Failure
                    | Summary::Timeout => {
                        eprintln!("incomplete mutation: {}", mutant.name);
                        return Err(AssuranceError::Results);
                    }
                }
            }
        }
    }
    if !baseline
        || seen.len() != inventory.mutants.len()
        || caught != lab.caught
        || unviable != lab.unviable
    {
        return Err(AssuranceError::Results);
    }
    let undetected: Vec<&'static str> = Invariant::ALL
        .iter()
        .filter(|invariant| !covered.contains(invariant))
        .map(|invariant| invariant.label())
        .collect();
    if !undetected.is_empty() {
        return Err(AssuranceError::UndetectedMutationScopes(undetected));
    }
    println!("core mutation: {caught} caught; {unviable} unviable; every declared invariant detected a viable mutation");
    Ok(())
}
