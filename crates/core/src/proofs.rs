use crate::{
    AttendedStart, AttendedTransfer, AudioGate, Call, CallEvent, CallPairDecision, CallPairError,
    CallPairState, CallState, ConnectionClaim, CoreError, DestinationAction, DestinationEvent,
    DestinationWait, DialFailure, DialFork, DialForkDecision, DialForkError, DialForkOutcome,
    DialForkState, DialToken, DtmfDigit, DtmfError, DtmfSequence, DtmfTiming, MediaConnection,
    MediaState, MediaTaskError, MediaTaskKind, MediaTaskState, MediaTasks, MuteDirection,
    OwnedCallPair, PeerMediaDirection, SettingsError, SettingsLifetimes, Transfer,
    TransferDecision, TransferError, TransferOutcome, TransferState, TransferToken, Transition,
    Wake,
};

mod audio;
mod calls;
mod digits;
mod forwarding;
mod media;
mod origination;
mod progress;
mod recording;
mod settings;
mod slots;
mod transfer;
mod wake;

#[derive(Clone, Copy, kani::Arbitrary)]
enum Input {
    Ring,
    AdmitEarly,
    Answer,
    Cancel,
    Hangup,
    Timeout,
    Claim,
    Connect,
    Hold,
    Resume,
    Mute,
    Unmute,
    Join,
    Leave,
    PeerInactive,
}

#[derive(Clone, Copy, kani::Arbitrary)]
enum Terminal {
    Cancel,
    Hangup,
    Timeout,
}

#[derive(Clone, Copy, kani::Arbitrary)]
enum SymbolicPeerDirection {
    SendReceive,
    SendOnly,
    ReceiveOnly,
    Inactive,
}

impl Terminal {
    fn event(self) -> CallEvent {
        match self {
            Self::Cancel => CallEvent::Cancel,
            Self::Hangup => CallEvent::Hangup,
            Self::Timeout => CallEvent::Timeout,
        }
    }
}

impl SymbolicPeerDirection {
    const fn value(self) -> PeerMediaDirection {
        match self {
            Self::SendReceive => PeerMediaDirection::SendReceive,
            Self::SendOnly => PeerMediaDirection::SendOnly,
            Self::ReceiveOnly => PeerMediaDirection::ReceiveOnly,
            Self::Inactive => PeerMediaDirection::Inactive,
        }
    }
}

fn input(call: Call, operation: Input) -> Call {
    let result = match operation {
        Input::Ring => Ok(call.apply(CallEvent::Ring).call()),
        Input::AdmitEarly => {
            let admitted = call.admit_early_media();
            assert_eq!(admitted.is_ok(), call.state() == CallState::Ringing);
            match admitted {
                Ok(early) => {
                    assert_eq!(early.state(), CallState::Ringing);
                    assert_eq!(early.media(), MediaState::Early);
                    assert_eq!(early.generation(), call.generation());
                    assert_eq!(early.media_connection(), call.media_connection());
                    assert_eq!(early.connection_claim(), call.connection_claim());
                    assert_eq!(early.mute, call.mute);
                    assert_eq!(early.peer_direction(), call.peer_direction());
                    assert_eq!(early.bridge(), call.bridge());
                    assert_eq!(early.audio_gate(), AudioGate::Closed);
                    assert_eq!(
                        early.generated_audio_gate(),
                        call.peer_direction.restrict(call.mute)
                    );
                    assert_eq!(early.admit_early_media(), Ok(early));
                    let answered = early.apply(CallEvent::Answer).call();
                    assert_eq!(
                        answered,
                        Call {
                            state: CallState::Up,
                            media: MediaState::Active,
                            ..early
                        }
                    );
                }
                Err(error) => assert_eq!(
                    error,
                    if call.state() == CallState::Ended {
                        CoreError::Ended
                    } else {
                        CoreError::NotRinging
                    }
                ),
            }
            admitted
        }
        Input::Answer => Ok(call.apply(CallEvent::Answer).call()),
        Input::Cancel => Ok(call.apply(CallEvent::Cancel).call()),
        Input::Hangup => Ok(call.apply(CallEvent::Hangup).call()),
        Input::Timeout => Ok(call.apply(CallEvent::Timeout).call()),
        Input::Claim => call.claim_connection(),
        Input::Connect => Ok(call.connect_media().call()),
        Input::Hold => call.hold(),
        Input::Resume => call.resume(),
        Input::Mute => call.mute(MuteDirection::Both),
        Input::Unmute => call.unmute(MuteDirection::Both),
        Input::Join => call.join(1),
        Input::Leave => call.leave(1),
        Input::PeerInactive => call.with_peer_direction(PeerMediaDirection::Inactive),
    };
    match result {
        Ok(updated) => updated,
        Err(
            CoreError::ConnectionClaimed
            | CoreError::Ended
            | CoreError::NotAnswered
            | CoreError::NotRinging
            | CoreError::NotHeld
            | CoreError::AlreadyBridged
            | CoreError::WrongBridge,
        ) => call,
    }
}

#[kani::proof]
#[kani::unwind(12)]
fn connection_claims_are_exclusive() {
    let generation: u64 = kani::any();
    let answered: bool = kani::any();
    let call = if answered {
        Call::outgoing(generation).apply(CallEvent::Answer).call()
    } else {
        Call::outgoing(generation)
    };
    assert_eq!(call.connection_claim(), ConnectionClaim::Available);
    let Ok(claimed) = call.claim_connection() else {
        assert!(false, "first connection claim failed");
        return;
    };
    assert_eq!(claimed.connection_claim(), ConnectionClaim::Claimed);
    assert_eq!(claimed.generation(), generation);
    assert!(claimed.claim_connection() == Err(CoreError::ConnectionClaimed));
    let ended = claimed.apply(kani::any::<Terminal>().event()).call();
    assert_eq!(ended.connection_claim(), ConnectionClaim::Released);
    assert_eq!(ended.claim_connection(), Err(CoreError::Ended));
    kani::cover!(answered);
    kani::cover!(!answered);
}

#[kani::proof]
#[kani::unwind(12)]
fn failed_transfers_restore_only_the_original_live_pair() {
    let token = TransferToken::new(kani::any());
    let candidate = TransferToken::new(kani::any());
    let first: u64 = kani::any();
    let second: u64 = kani::any();
    let prior: u64 = kani::any();
    let bridge: u64 = kani::any();
    let connected = |generation| {
        Call::incoming(generation)
            .apply(CallEvent::Answer)
            .call()
            .join(prior)
    };
    let (Ok(left), Ok(right)) = (connected(first), connected(second)) else {
        assert!(false, "the original calls failed to join");
        return;
    };
    kani::cover!(first == second);
    if first == second {
        assert!(matches!(
            Transfer::begin(token, left, right),
            Err(TransferError::Participants)
        ));
        return;
    }
    let Ok(start) = Transfer::begin(token, left, right) else {
        assert!(false, "the original pair could not transfer");
        return;
    };
    let mut transfer = start.transfer;
    let finished: bool = kani::any();
    if finished {
        assert!(matches!(
            transfer.finish(token, TransferOutcome::Succeeded),
            TransferDecision::Finished { .. }
        ));
    }
    let source = arbitrary_call();
    let peer = arbitrary_call();
    let valid = !finished
        && token == candidate
        && prior != bridge
        && source.generation() == first
        && peer.generation() == second
        && source.state() == CallState::Up
        && peer.state() == CallState::Up
        && source.bridge().is_none()
        && peer.bridge().is_none();
    let before = transfer;
    let restored = transfer.recover(candidate, bridge, source, peer);
    assert_eq!(restored.is_some(), valid);
    if let Some((a, b)) = restored {
        assert_eq!(a.leave(bridge), Ok(source));
        assert_eq!(b.leave(bridge), Ok(peer));
        assert_eq!(
            transfer.state(),
            TransferState::Finished(TransferOutcome::Failed)
        );
        let terminal = transfer;
        assert!(transfer.recover(token, bridge, source, peer).is_none());
        assert_eq!(transfer, terminal);
    } else {
        assert_eq!(transfer, before);
    }
    kani::cover!(valid);
    kani::cover!(valid && source.media() == MediaState::Held);
    kani::cover!(valid && first == 64 && second == 1);
    kani::cover!(!valid && !finished && token == candidate && peer.state() == CallState::Ended);
}

#[kani::proof]
#[kani::unwind(12)]
fn bridge_membership_is_exclusive() {
    let generation: u64 = kani::any();
    let bridge: u64 = kani::any();
    let other: u64 = kani::any();
    if bridge == other {
        return;
    }
    let call = Call::outgoing(generation);
    assert_eq!(call.join(bridge), Err(CoreError::NotAnswered));
    let Ok(joined) = call.apply(CallEvent::Answer).call().join(bridge) else {
        assert!(false, "bridge join failed");
        return;
    };
    assert_eq!(joined.bridge(), Some(bridge));
    assert!(joined.join(other) == Err(CoreError::AlreadyBridged));
    assert!(joined.leave(other) == Err(CoreError::WrongBridge));
    let Ok(left) = joined.leave(bridge) else {
        assert!(false, "bridge exit failed");
        return;
    };
    assert_eq!(left.bridge(), None);
    let Ok(rejoined) = left.join(other) else {
        assert!(false, "bridge replacement failed");
        return;
    };
    let ended = rejoined.apply(kani::any::<Terminal>().event()).call();
    assert_eq!(ended.bridge(), None);
    assert_eq!(ended.join(bridge), Err(CoreError::Ended));
    assert_eq!(ended.generation(), generation);
    kani::cover!(bridge == u64::MAX);
}

#[kani::proof]
#[kani::unwind(12)]
fn cancellation_releases_every_media_slot() {
    let generation: u64 = kani::any();
    let mut tasks = MediaTasks::new(generation);
    let mut tokens = [None; 8];
    for token in &mut tokens {
        let Ok(reserved) = tasks.reserve(MediaTaskKind::Playback) else {
            assert!(false, "media slot reservation failed");
            return;
        };
        *token = Some(reserved);
    }
    assert!(tasks.reserve(MediaTaskKind::Playback) == Err(MediaTaskError::Capacity));
    let released = tasks.cancel();
    assert!(released == tokens);
    assert!(tasks.cancel() == [None; 8]);
    for token in tokens {
        let Some(token) = token else {
            assert!(false, "reserved media token missing");
            return;
        };
        assert!(tasks.state(token).is_none());
        assert!(tasks.start(token) == Err(MediaTaskError::Ended));
        assert!(tasks.pause(token) == Err(MediaTaskError::Ended));
        assert!(tasks.resume(token) == Err(MediaTaskError::Ended));
        assert!(!tasks.finish(token));
    }
    assert!(tasks.reserve(MediaTaskKind::Playback) == Err(MediaTaskError::Ended));
    assert!(tasks.reserve(MediaTaskKind::Recording) == Err(MediaTaskError::Ended));
    kani::cover!(generation == u64::MAX);
}

#[kani::proof]
#[kani::unwind(12)]
fn media_tokens_do_not_cross_generations() {
    let generation: u64 = kani::any();
    let other_generation: u64 = kani::any();
    if generation == other_generation {
        return;
    }
    let recording: bool = kani::any();
    let kind = if recording {
        MediaTaskKind::Recording
    } else {
        MediaTaskKind::Playback
    };
    let mut prior = MediaTasks::new(generation);
    let mut current = MediaTasks::new(other_generation);
    let Ok(old) = prior.reserve(kind) else {
        assert!(false, "prior media reservation failed");
        return;
    };
    let Ok(new) = current.reserve(kind) else {
        assert!(false, "current media reservation failed");
        return;
    };
    assert!(old != new);
    assert!(current.state(old).is_none());
    assert!(current.start(old) == Err(MediaTaskError::Unknown));
    assert!(!current.finish(old));
    assert!(current.state(new) == Some(MediaTaskState::Queued));
    prior.cancel();
    assert!(!current.finish(old));
    assert!(current.state(new) == Some(MediaTaskState::Queued));
    assert!(current.finish(new));
    assert!(!current.finish(new));
    kani::cover!(recording);
    kani::cover!(!recording);
}

#[derive(Clone, Copy, kani::Arbitrary)]
enum TransferObservation {
    Succeeded,
    Failed,
    Cancelled,
    TransferorEnded,
    TransfereeEnded,
    ObservedResult,
}

#[derive(Clone, Copy, kani::Arbitrary)]
enum TransferCallState {
    Down,
    Ringing,
    Up,
    Ended,
}

fn transfer_proof_call(
    generation: u64,
    state: TransferCallState,
    bridge: Option<u64>,
    flags: [bool; 4],
) -> Result<Call, CoreError> {
    let mut call = Call::outgoing(generation);
    call = match state {
        TransferCallState::Down => call,
        TransferCallState::Ringing => call.apply(CallEvent::Ring).call(),
        TransferCallState::Up => call.apply(CallEvent::Answer).call(),
        TransferCallState::Ended => call.apply(CallEvent::Hangup).call(),
    };
    if call.state() == CallState::Up {
        if flags[0] {
            call = call.connect_media().call();
        }
        if flags[1] {
            call = call.hold()?;
        }
        if flags[2] {
            call = call.mute(MuteDirection::Both)?;
        }
        if flags[3] {
            call = call.claim_connection()?;
        }
        if let Some(bridge) = bridge {
            call = call.join(bridge)?;
        }
    }
    Ok(call)
}

#[kani::proof]
#[kani::unwind(12)]
fn transfer_completion_is_absorbing() {
    let generation: u64 = kani::any();
    let other_generation: u64 = kani::any();
    let token = TransferToken::new(kani::any());
    let other = TransferToken::new(kani::any());
    let Ok(left) = transfer_proof_call(generation, TransferCallState::Up, Some(1), [false; 4])
    else {
        assert!(false, "transferor construction failed");
        return;
    };
    let Ok(right) =
        transfer_proof_call(other_generation, TransferCallState::Up, Some(1), [false; 4])
    else {
        assert!(false, "transferee construction failed");
        return;
    };
    let started = Transfer::begin(token, left, right);
    kani::cover!(generation == other_generation);
    if generation == other_generation {
        assert_eq!(started, Err(TransferError::Participants));
        return;
    }
    let Ok(start) = started else {
        assert!(false, "valid transfer was rejected");
        return;
    };
    let mut transfer = start.transfer;
    let mut released = 0;
    let mut terminal = None;
    for observation in kani::any::<[TransferObservation; 4]>() {
        let decision = match observation {
            TransferObservation::Succeeded => transfer.finish(token, TransferOutcome::Succeeded),
            TransferObservation::Failed => transfer.finish(token, TransferOutcome::Failed),
            TransferObservation::Cancelled => transfer.finish(token, TransferOutcome::Cancelled),
            TransferObservation::TransferorEnded => transfer.participant_ended(token, generation),
            TransferObservation::TransfereeEnded => {
                transfer.participant_ended(token, other_generation)
            }
            TransferObservation::ObservedResult => {
                transfer.finish(other, TransferOutcome::Succeeded)
            }
        };
        match decision {
            TransferDecision::Ignore => {}
            TransferDecision::Finished { outcome, release } => {
                assert_eq!(release, token);
                assert!(terminal.is_none());
                released += 1;
                terminal = Some(outcome);
            }
        }
        assert!(released <= 1);
        assert_eq!(
            transfer.state(),
            terminal.map_or(TransferState::Proceeding, TransferState::Finished)
        );
    }
    kani::cover!(released == 0);
    kani::cover!(token == other);
    kani::cover!(token != other);
    kani::cover!(terminal == Some(TransferOutcome::Succeeded));
    kani::cover!(terminal == Some(TransferOutcome::Failed));
    kani::cover!(terminal == Some(TransferOutcome::Cancelled));
}

#[kani::proof]
#[kani::unwind(12)]
fn transfer_observations_stay_in_their_generation() {
    let generation: u64 = kani::any();
    let other_generation: u64 = kani::any();
    let token = TransferToken::new(kani::any());
    let other = TransferToken::new(kani::any());
    let Ok(left) = transfer_proof_call(generation, TransferCallState::Up, Some(1), [false; 4])
    else {
        assert!(false, "transferor construction failed");
        return;
    };
    let Ok(right) =
        transfer_proof_call(other_generation, TransferCallState::Up, Some(1), [false; 4])
    else {
        assert!(false, "transferee construction failed");
        return;
    };
    let started = Transfer::begin(token, left, right);
    kani::cover!(generation == other_generation);
    if generation == other_generation {
        assert_eq!(started, Err(TransferError::Participants));
        return;
    }
    let Ok(start) = started else {
        assert!(false, "valid transfer was rejected");
        return;
    };
    let mut transfer = start.transfer;
    let finished: bool = kani::any();
    if finished {
        assert_eq!(
            transfer.finish(token, TransferOutcome::Succeeded),
            TransferDecision::Finished {
                outcome: TransferOutcome::Succeeded,
                release: token
            }
        );
    }
    kani::cover!(token == other && finished);
    kani::cover!(token == other && !finished);
    kani::cover!(token != other && finished);
    kani::cover!(token != other && !finished);
    if token == other {
        let decision = transfer.finish(other, TransferOutcome::Succeeded);
        let expected = if finished {
            TransferDecision::Ignore
        } else {
            TransferDecision::Finished {
                outcome: TransferOutcome::Succeeded,
                release: token,
            }
        };
        assert!(decision == expected);
        assert_eq!(
            transfer.state(),
            TransferState::Finished(TransferOutcome::Succeeded)
        );
        assert_eq!(
            transfer.participant_ended(other, other_generation),
            TransferDecision::Ignore
        );
        return;
    }
    let before = transfer;
    assert_eq!(
        transfer.finish(other, TransferOutcome::Succeeded),
        TransferDecision::Ignore
    );
    assert_eq!(
        transfer.participant_ended(other, other_generation),
        TransferDecision::Ignore
    );
    assert_eq!(
        transfer.participant_ended(token, generation),
        TransferDecision::Ignore
    );
    assert!(transfer == before);
    kani::cover!(finished);
    kani::cover!(!finished);
}

#[kani::proof]
#[kani::unwind(12)]
fn transfer_detachment_preserves_live_calls() {
    let token = TransferToken::new(kani::any());
    let Ok(left) = transfer_proof_call(kani::any(), kani::any(), kani::any(), kani::any()) else {
        assert!(false, "transferor construction failed");
        return;
    };
    let Ok(right) = transfer_proof_call(kani::any(), kani::any(), kani::any(), kani::any()) else {
        assert!(false, "transferee construction failed");
        return;
    };
    let valid = left.generation() != right.generation()
        && left.state() == CallState::Up
        && right.state() == CallState::Up
        && left.bridge().is_some()
        && left.bridge() == right.bridge();
    match Transfer::begin(token, left, right) {
        Ok(start) => {
            assert!(valid);
            assert_eq!(Some(start.release_bridge), left.bridge());
            for (before, after) in [(left, start.transferor), (right, start.transferee)] {
                assert_eq!(after.generation(), before.generation());
                assert_eq!(after.state(), CallState::Up);
                assert_eq!(after.bridge(), None);
                assert_eq!(after.media(), before.media());
                assert_eq!(after.media_connection(), before.media_connection());
                assert_eq!(after.connection_claim(), before.connection_claim());
                assert_eq!(after.audio_gate(), before.audio_gate());
                assert_eq!(after.generated_audio_gate(), before.generated_audio_gate());
                assert_eq!(after.peer_direction(), before.peer_direction());
            }
            assert_eq!(start.transfer.state(), TransferState::Proceeding);
        }
        Err(TransferError::Participants | TransferError::NotAnswered | TransferError::Bridge) => {
            assert!(!valid);
        }
    }
    kani::cover!(valid);
    kani::cover!(!valid);
}

fn arbitrary_call() -> Call {
    Call {
        generation: kani::any(),
        state: match kani::any::<u8>() {
            0 => CallState::Down,
            1 => CallState::Ringing,
            2 => CallState::Up,
            _ => CallState::Ended,
        },
        media: match kani::any::<u8>() {
            0 => MediaState::Waiting,
            1 => MediaState::Early,
            2 => MediaState::Active,
            3 => MediaState::Held,
            _ => MediaState::Released,
        },
        connection: match kani::any::<u8>() {
            0 => MediaConnection::Pending,
            1 => MediaConnection::Connected,
            _ => MediaConnection::Released,
        },
        connection_claim: match kani::any::<u8>() {
            0 => ConnectionClaim::Available,
            1 => ConnectionClaim::Claimed,
            _ => ConnectionClaim::Released,
        },
        mute: match kani::any::<u8>() {
            0 => AudioGate::Open,
            1 => AudioGate::IncomingMuted,
            2 => AudioGate::OutgoingMuted,
            _ => AudioGate::Closed,
        },
        peer_direction: match kani::any::<u8>() {
            0 => PeerMediaDirection::SendReceive,
            1 => PeerMediaDirection::SendOnly,
            2 => PeerMediaDirection::ReceiveOnly,
            _ => PeerMediaDirection::Inactive,
        },
        bridge: kani::any(),
    }
}

#[kani::proof]
#[kani::unwind(17)]
fn attended_handoff_preserves_calls_and_bridge_ownership() {
    let transferor = arbitrary_call();
    let transferee = arbitrary_call();
    let consultation = arbitrary_call();
    let target = arbitrary_call();
    let bridge = kani::any();
    let token = TransferToken::new(kani::any());
    let distinct = transferor.generation() != transferee.generation()
        && transferor.generation() != consultation.generation()
        && transferor.generation() != target.generation()
        && transferee.generation() != consultation.generation()
        && transferee.generation() != target.generation()
        && consultation.generation() != target.generation();
    let answered = transferor.state() == CallState::Up
        && transferee.state() == CallState::Up
        && consultation.state() == CallState::Up
        && target.state() == CallState::Up;
    let bridges = transferor.bridge().is_some()
        && consultation.bridge().is_some()
        && transferor.bridge() == transferee.bridge()
        && consultation.bridge() == target.bridge()
        && transferor.bridge() != consultation.bridge()
        && Some(bridge) != transferor.bridge()
        && Some(bridge) != consultation.bridge();
    let result =
        AttendedTransfer::begin(token, bridge, transferor, transferee, consultation, target);
    match result {
        Ok(start) => {
            assert!(distinct && answered && bridges);
            assert_eq!(Some(start.release_bridges[0]), transferor.bridge());
            assert_eq!(Some(start.release_bridges[1]), consultation.bridge());
            assert_eq!(
                start.transferor,
                Call {
                    bridge: None,
                    ..transferor
                }
            );
            assert_eq!(
                start.consultation,
                Call {
                    bridge: None,
                    ..consultation
                }
            );
            assert_eq!(
                start.transferee,
                Call {
                    bridge: Some(bridge),
                    ..transferee
                }
            );
            assert_eq!(
                start.target,
                Call {
                    bridge: Some(bridge),
                    ..target
                }
            );
            assert_eq!(start.pair.bridge(), bridge);
            assert_eq!(
                start.pair.generations(),
                [transferee.generation(), target.generation()]
            );
            assert_eq!(start.pair.state(), CallPairState::Linked);
            assert_eq!(start.transfer.state(), TransferState::Proceeding);
        }
        Err(TransferError::Participants) => assert!(!distinct),
        Err(TransferError::NotAnswered) => assert!(distinct && !answered),
        Err(TransferError::Bridge) => assert!(distinct && answered && !bridges),
    }
    kani::cover!(result.is_ok());
    kani::cover!(result == Err(TransferError::Participants));
    kani::cover!(result == Err(TransferError::NotAnswered));
    kani::cover!(result == Err(TransferError::Bridge));
}

fn joined_phone(generation: u64, bridge: u64) -> Call {
    let call = transfer_proof_call(generation, TransferCallState::Up, Some(bridge), kani::any());
    let Ok(joined) = call else {
        assert!(
            false,
            "an answered phone must be able to join an unused bridge"
        );
        return Call::outgoing(generation);
    };
    assert!(calls::consistent(joined));
    joined
}

fn attended_proof_start(
    generations: [u64; 4],
    token: TransferToken,
) -> Result<AttendedStart, TransferError> {
    AttendedTransfer::begin(
        token,
        3,
        joined_phone(generations[0], 1),
        joined_phone(generations[1], 1),
        joined_phone(generations[2], 2),
        joined_phone(generations[3], 2),
    )
}

#[derive(Clone, Copy, kani::Arbitrary)]
enum AttendedOutcome {
    Succeeded,
    Failed,
    Cancelled,
}

impl AttendedOutcome {
    const fn value(self) -> TransferOutcome {
        match self {
            Self::Succeeded => TransferOutcome::Succeeded,
            Self::Failed => TransferOutcome::Failed,
            Self::Cancelled => TransferOutcome::Cancelled,
        }
    }
}

#[kani::proof]
#[kani::unwind(17)]
fn attended_progress_stays_in_the_current_generation() {
    let generations: [u64; 4] = kani::any();
    let token = TransferToken::new(kani::any());
    let observed = TransferToken::new(kani::any());
    let result = attended_proof_start(generations, token);
    let Ok(start) = result else {
        assert_eq!(result, Err(TransferError::Participants));
        return;
    };
    assert!(calls::consistent(start.transferor));
    assert!(calls::consistent(start.transferee));
    assert!(calls::consistent(start.consultation));
    assert!(calls::consistent(start.target));
    let outcome = kani::any::<AttendedOutcome>().value();
    let mut terminal = start.transfer;
    let decision = terminal.finish(observed, outcome);
    if observed == token {
        assert_eq!(
            decision,
            TransferDecision::Finished {
                outcome,
                release: token
            }
        );
        assert_eq!(terminal.state(), TransferState::Finished(outcome));
    } else {
        assert_eq!(decision, TransferDecision::Ignore);
        assert_eq!(terminal, start.transfer);
    }
    let generation = kani::any();
    let mut participant = start.transfer;
    let decision = participant.participant_ended(observed, generation);
    if observed == token && (generation == generations[1] || generation == generations[3]) {
        assert_eq!(
            decision,
            TransferDecision::Finished {
                outcome: TransferOutcome::Cancelled,
                release: token
            },
        );
        assert_eq!(
            participant.state(),
            TransferState::Finished(TransferOutcome::Cancelled)
        );
    } else {
        assert_eq!(decision, TransferDecision::Ignore);
        assert_eq!(participant, start.transfer);
    }
    kani::cover!(observed == token);
    kani::cover!(observed != token);
    kani::cover!(observed == token && generation == generations[0]);
    kani::cover!(observed == token && generation == generations[1]);
    kani::cover!(observed == token && generation == generations[2]);
    kani::cover!(observed == token && generation == generations[3]);
}

#[derive(Clone, Copy, kani::Arbitrary)]
enum AttendedObservation {
    Result {
        token: u64,
        outcome: AttendedOutcome,
    },
    End {
        token: u64,
        generation: u64,
    },
}

#[kani::proof]
#[kani::unwind(12)]
fn attended_completion_is_absorbing() {
    let generations: [u64; 4] = kani::any();
    let token = TransferToken::new(kani::any());
    let result = attended_proof_start(generations, token);
    let Ok(start) = result else {
        assert_eq!(result, Err(TransferError::Participants));
        return;
    };
    let mut transfer = start.transfer;
    let mut finished = None;
    let mut releases = 0;
    let mut foreign = false;
    for observation in kani::any::<[AttendedObservation; 4]>() {
        let (observed, outcome, decision) = match observation {
            AttendedObservation::Result {
                token: observed,
                outcome,
            } => {
                let observed = TransferToken::new(observed);
                let outcome = outcome.value();
                (observed, Some(outcome), transfer.finish(observed, outcome))
            }
            AttendedObservation::End {
                token: observed,
                generation,
            } => {
                let observed = TransferToken::new(observed);
                let outcome = if generation == generations[1] || generation == generations[3] {
                    Some(TransferOutcome::Cancelled)
                } else {
                    None
                };
                (
                    observed,
                    outcome,
                    transfer.participant_ended(observed, generation),
                )
            }
        };
        foreign |= observed != token;
        if let Some(outcome) = outcome.filter(|_| finished.is_none() && observed == token) {
            assert_eq!(
                decision,
                TransferDecision::Finished {
                    outcome,
                    release: token
                }
            );
            finished = Some(outcome);
            releases += 1;
        } else {
            assert_eq!(decision, TransferDecision::Ignore);
        }
        assert_eq!(
            transfer.state(),
            finished.map_or(TransferState::Proceeding, TransferState::Finished)
        );
        assert!(releases <= 1);
    }
    assert_eq!(releases, usize::from(finished.is_some()));
    kani::cover!(finished == Some(TransferOutcome::Succeeded));
    kani::cover!(finished == Some(TransferOutcome::Failed));
    kani::cover!(finished == Some(TransferOutcome::Cancelled));
    kani::cover!(foreign);
}

#[kani::proof]
#[kani::unwind(17)]
fn owned_pair_departures_stay_with_the_current_bridge_and_generations() {
    let left = arbitrary_call();
    let right = arbitrary_call();
    let distinct = left.generation() != right.generation();
    let answered = left.state() == CallState::Up && right.state() == CallState::Up;
    let bridged = left.bridge().is_some() && left.bridge() == right.bridge();
    let result = OwnedCallPair::new(left, right);
    let mut ended_peer = false;
    let mut released_bridge = false;
    let mut ignored = false;
    match result {
        Ok(mut pair) => {
            assert!(distinct && answered && bridged);
            assert_eq!(Some(pair.bridge()), left.bridge());
            assert_eq!(pair.generations(), [left.generation(), right.generation()]);
            assert_eq!(pair.state(), CallPairState::Linked);
            let before = pair;
            let observed_bridge = kani::any();
            let generation = kani::any();
            let current_peer = if kani::any::<bool>() {
                Some(arbitrary_call())
            } else {
                None
            };
            let current = observed_bridge == pair.bridge()
                && (generation == left.generation() || generation == right.generation());
            let peer = if generation == left.generation() {
                right.generation()
            } else {
                left.generation()
            };
            let can_end = current_peer.is_some_and(|call| {
                call.generation() == peer
                    && call.bridge() == left.bridge()
                    && call.state() == CallState::Up
            });
            let decision = pair.participant_ended(observed_bridge, generation, current_peer);
            if current && can_end {
                assert_eq!(
                    decision,
                    CallPairDecision::EndPeer {
                        peer,
                        release: before.bridge()
                    }
                );
                assert_eq!(pair.state(), CallPairState::Released);
                ended_peer = true;
            } else if current {
                assert_eq!(
                    decision,
                    CallPairDecision::ReleaseBridge {
                        release: before.bridge()
                    }
                );
                assert_eq!(pair.state(), CallPairState::Released);
                released_bridge = true;
            } else {
                assert_eq!(decision, CallPairDecision::Ignore);
                assert_eq!(pair, before);
                ignored = true;
            }
            assert_eq!(pair.bridge(), before.bridge());
            assert_eq!(pair.generations(), before.generations());
        }
        Err(CallPairError::Participants) => assert!(!distinct),
        Err(CallPairError::NotAnswered) => assert!(distinct && !answered),
        Err(CallPairError::Bridge) => assert!(distinct && answered && !bridged),
    }
    kani::cover!(result.is_ok());
    kani::cover!(result == Err(CallPairError::Participants));
    kani::cover!(result == Err(CallPairError::NotAnswered));
    kani::cover!(result == Err(CallPairError::Bridge));
    kani::cover!(ended_peer);
    kani::cover!(released_bridge);
    kani::cover!(ignored);
}

#[kani::proof]
#[kani::unwind(17)]
fn restored_calls_ignore_retired_bridges_after_a_second_transfer() {
    let generations = kani::any::<[u64; 4]>();
    let handoff_token = TransferToken::new(3);
    let Ok(mut handoff) = attended_proof_start(generations, handoff_token) else {
        assert!(generations
            .iter()
            .enumerate()
            .any(|(i, g)| generations[..i].contains(g)));
        return;
    };
    assert_eq!(
        handoff
            .transfer
            .finish(handoff_token, TransferOutcome::Succeeded),
        TransferDecision::Finished {
            outcome: TransferOutcome::Succeeded,
            release: handoff_token
        }
    );
    let reverse: bool = kani::any();
    let (source, other) = if reverse {
        (handoff.target, handoff.transferee)
    } else {
        (handoff.transferee, handoff.target)
    };
    let token = TransferToken::new(4);
    let Ok(mut next) = Transfer::begin(token, source, other) else {
        assert!(false, "both surviving phones can transfer");
        return;
    };
    let retired = handoff.pair.bridge();
    assert_eq!(next.release_bridge, retired);
    assert_eq!(
        handoff.pair.retire(retired),
        CallPairDecision::ReleaseBridge { release: retired }
    );
    assert_eq!(handoff.pair.retire(retired), CallPairDecision::Ignore);
    assert_eq!(
        next.transfer
            .finish(handoff_token, kani::any::<AttendedOutcome>().value()),
        TransferDecision::Ignore
    );
    let bridge = kani::any::<u64>().max(5);
    let Ok(expected_source) = source.leave(retired).and_then(|call| call.join(bridge)) else {
        assert!(false, "the source must still be on the transfer bridge");
        return;
    };
    let Some((left, right)) =
        next.transfer
            .recover(token, bridge, next.transferor, next.transferee)
    else {
        assert!(false, "both live phones must regain their call");
        return;
    };
    assert_eq!(left, expected_source);
    assert_eq!(right.leave(bridge), other.leave(retired));
    assert!(calls::consistent(left) && calls::consistent(right));
    let (parent, peer) = if reverse {
        (right, left)
    } else {
        (left, right)
    };
    let Ok(mut pair) = OwnedCallPair::new(parent, peer) else {
        assert!(false, "recovery must recreate the pair");
        return;
    };
    assert_eq!(pair.generations(), handoff.pair.generations());
    assert_eq!(pair.bridge(), bridge);
    let (ending, survivor) = if kani::any() {
        (parent, peer)
    } else {
        (peer, parent)
    };
    let stale = kani::any::<u64>();
    let linked = pair;
    if stale != bridge {
        assert_eq!(pair.retire(stale), CallPairDecision::Ignore);
        assert_eq!(
            pair.participant_ended(stale, ending.generation(), Some(survivor)),
            CallPairDecision::Ignore
        );
        assert_eq!(pair, linked);
    }
    assert_eq!(
        handoff
            .pair
            .participant_ended(retired, ending.generation(), Some(survivor)),
        CallPairDecision::Ignore
    );
    assert_eq!(
        pair.participant_ended(bridge, ending.generation(), Some(survivor)),
        CallPairDecision::EndPeer {
            peer: survivor.generation(),
            release: bridge
        }
    );
    assert_eq!(pair.retire(bridge), CallPairDecision::Ignore);
    assert_eq!(
        pair.participant_ended(bridge, survivor.generation(), Some(ending)),
        CallPairDecision::Ignore
    );
    let source_ended = ending.generation() == source.generation();
    assert_eq!(source_ended, ending == left);
    assert_eq!(!source_ended, ending == right);
    kani::cover!(reverse && stale == retired && source_ended);
    kani::cover!(!reverse && stale == retired && !source_ended);
    kani::cover!(stale == 1 && parent.media() == MediaState::Held);
    kani::cover!(stale == 2 && peer.media() == MediaState::Active);
    kani::cover!(bridge == u64::MAX && stale == bridge - 1);
    kani::cover!(stale > bridge && source_ended);
}

#[kani::proof]
#[kani::unwind(17)]
fn owned_pair_release_is_absorbing() {
    let generations: [u64; 2] = kani::any();
    let bridge = kani::any();
    let result = OwnedCallPair::new(
        joined_phone(generations[0], bridge),
        joined_phone(generations[1], bridge),
    );
    let Ok(mut pair) = result else {
        assert_eq!(result, Err(CallPairError::Participants));
        return;
    };
    let mut released = false;
    let mut releases = 0;
    let mut ended_peer = false;
    let mut retired = false;
    let mut moved_peer = false;
    for _ in 0..4 {
        let observed_bridge = kani::any();
        let generation = kani::any();
        let retire: bool = kani::any();
        let current_peer = if kani::any::<bool>() {
            Some(arbitrary_call())
        } else {
            None
        };
        let member = generation == generations[0] || generation == generations[1];
        let current = !released && observed_bridge == bridge && (retire || member);
        let peer = if generation == generations[0] {
            generations[1]
        } else {
            generations[0]
        };
        let can_end = current_peer.is_some_and(|call| {
            call.generation() == peer
                && call.bridge() == Some(bridge)
                && call.state() == CallState::Up
        });
        let decision = if retire {
            pair.retire(observed_bridge)
        } else {
            pair.participant_ended(observed_bridge, generation, current_peer)
        };
        if current {
            if !retire && can_end {
                assert_eq!(
                    decision,
                    CallPairDecision::EndPeer {
                        peer,
                        release: bridge
                    }
                );
                ended_peer = true;
            } else {
                assert_eq!(
                    decision,
                    CallPairDecision::ReleaseBridge { release: bridge }
                );
            }
            retired |= retire;
            moved_peer |= !retire
                && current_peer.is_some_and(|call| {
                    call.generation() == peer
                        && call.bridge() != Some(bridge)
                        && call.state() == CallState::Up
                });
            released = true;
            releases += 1;
        } else {
            assert_eq!(decision, CallPairDecision::Ignore);
        }
        assert_eq!(
            pair.state(),
            if released {
                CallPairState::Released
            } else {
                CallPairState::Linked
            }
        );
        assert_eq!(pair.bridge(), bridge);
        assert_eq!(pair.generations(), generations);
        assert!(releases <= 1);
    }
    assert_eq!(releases, usize::from(released));
    kani::cover!(ended_peer);
    kani::cover!(retired);
    kani::cover!(moved_peer);
    kani::cover!(releases == 0);
}

#[derive(Debug, PartialEq, Eq)]
struct ProofFailure;

fn reference_lifetime(owner: u128, reverse: bool) -> Result<(), ProofFailure> {
    let mut settings = SettingsLifetimes::new(owner);
    let current = settings.current();
    let current_slot = settings.slot(current).map_err(|_| ProofFailure)?;
    let private: bool = kani::any();
    let (first, slot) = if private {
        settings.retain_unpublished().map_err(|_| ProofFailure)?
    } else {
        (
            settings.retain(current).map_err(|_| ProofFailure)?,
            current_slot,
        )
    };
    assert_eq!(settings.current(), current);
    let initial = first.generation();
    let second = settings.retain(initial).map_err(|_| ProofFailure)?;
    let candidate = settings.prepare().map_err(|_| ProofFailure)?;
    let publication = settings.commit(candidate).map_err(|_| ProofFailure)?;
    assert_ne!(publication.generation(), initial);
    assert_eq!(publication.retired_slot(), private.then_some(current_slot));
    let (first, second) = if reverse {
        (second, first)
    } else {
        (first, second)
    };
    assert_eq!(settings.release(first).map_err(|_| ProofFailure)?, None);
    assert_eq!(settings.slot(initial).map_err(|_| ProofFailure)?, slot);
    assert_eq!(
        settings.release(second).map_err(|_| ProofFailure)?,
        Some(slot)
    );
    assert_eq!(settings.current(), publication.generation());
    Ok(())
}

#[kani::proof]
#[kani::unwind(3)]
fn settings_references_preserve_their_generation_until_release() {
    let reverse: bool = kani::any();
    let result = reference_lifetime(kani::any(), reverse);
    assert!(result.is_ok());
    kani::cover!(result.is_ok() && reverse);
    kani::cover!(result.is_ok() && !reverse);
}

fn candidate_scope(first_owner: u128, second_owner: u128) -> Result<(), ProofFailure> {
    if first_owner == second_owner {
        return Ok(());
    }
    let mut first = SettingsLifetimes::new(first_owner);
    let mut second = SettingsLifetimes::new(second_owner);
    let foreign = first.prepare().map_err(|_| ProofFailure)?;
    let cancelled = second.prepare().map_err(|_| ProofFailure)?;
    second.cancel(cancelled).map_err(|_| ProofFailure)?;
    let selected = second.prepare().map_err(|_| ProofFailure)?;
    let current = second.current();
    assert!(foreign.follows(first.current()));
    assert!(selected.follows(current));
    assert!(!foreign.follows(current));
    assert!(!current.matches_candidate(selected));
    for rejected in [foreign, cancelled] {
        assert!(second.cancel(rejected).is_err());
        assert!(second.commit(rejected).is_err());
        assert_eq!(second.current(), current);
    }
    let published = second.commit(selected).map_err(|_| ProofFailure)?;
    assert!(published.generation().matches_candidate(selected));
    assert!(!published.generation().matches_candidate(cancelled));
    assert!(!published.generation().matches_candidate(foreign));
    assert!(!selected.follows(published.generation()));
    assert_eq!(second.current(), published.generation());
    first.cancel(foreign).map_err(|_| ProofFailure)?;
    Ok(())
}

#[kani::proof]
#[kani::unwind(3)]
fn settings_candidates_cannot_cross_domains_or_replace_later_candidates() {
    let first: u128 = kani::any();
    let second: u128 = kani::any();
    let result = candidate_scope(first, second);
    assert!(result.is_ok());
    kani::cover!(first != second && result.is_ok());
}

fn foreign_reference(first_owner: u128, second_owner: u128) -> Result<(), ProofFailure> {
    if first_owner == second_owner {
        return Ok(());
    }
    let mut first = SettingsLifetimes::new(first_owner);
    let mut second = SettingsLifetimes::new(second_owner);
    let foreign = first.retain(first.current()).map_err(|_| ProofFailure)?;
    let local = second.retain(second.current()).map_err(|_| ProofFailure)?;
    let first_generation = foreign.generation();
    let second_generation = local.generation();
    let second_slot = second.slot(second_generation).map_err(|_| ProofFailure)?;
    let recovered = match second.release(foreign) {
        Err(error) => {
            assert!(matches!(&error, SettingsError::ForeignReference(_)));
            error.into_reference().ok_or(ProofFailure)?
        }
        Ok(_) => return Err(ProofFailure),
    };
    assert_eq!(recovered.generation(), first_generation);
    assert_eq!(first.release(recovered).map_err(|_| ProofFailure)?, None);
    let candidate = second.prepare().map_err(|_| ProofFailure)?;
    let published = second.commit(candidate).map_err(|_| ProofFailure)?;
    assert_eq!(published.retired_slot(), None);
    assert_eq!(
        second.slot(second_generation).map_err(|_| ProofFailure)?,
        second_slot
    );
    assert_eq!(
        second.release(local).map_err(|_| ProofFailure)?,
        Some(second_slot)
    );
    assert_eq!(second.current(), published.generation());
    Ok(())
}

#[kani::proof]
#[kani::unwind(3)]
fn settings_foreign_references_leave_both_domains_unchanged() {
    let first: u128 = kani::any();
    let second: u128 = kani::any();
    let result = foreign_reference(first, second);
    assert!(result.is_ok());
    kani::cover!(first != second && result.is_ok());
}

fn reference_count_boundary(owner: u128, references: u64) -> Result<(), SettingsError> {
    let (mut settings, generation) = SettingsLifetimes::reference_count_state(owner, references);
    let retained = settings.retain(generation);
    if let Some(expected) = references.checked_add(1) {
        let reference = retained?;
        assert_eq!(reference.generation(), generation);
        assert_eq!(settings.current_reference_count(), Some(expected));
    } else {
        assert!(matches!(retained, Err(SettingsError::ReferenceCapacity)));
        assert_eq!(settings.current_reference_count(), Some(references));
    }
    assert_eq!(settings.current(), generation);
    Ok(())
}

#[kani::proof]
#[kani::unwind(2)]
fn settings_reference_count_boundaries_preserve_publication() {
    let references: u64 = kani::any();
    let result = reference_count_boundary(kani::any(), references);
    assert!(result.is_ok());
    kani::cover!(result.is_ok() && references == u64::MAX);
    kani::cover!(result.is_ok() && references < u64::MAX);
}

#[kani::proof]
#[kani::unwind(2)]
fn destination_waits_expire_at_their_reported_deadline() {
    let now: u64 = kani::any();
    let probe: u64 = kani::any();
    let seconds: u16 = kani::any();
    let mut waiting = DestinationWait::new(now, seconds);
    let expected = now
        .checked_add(u64::from(seconds) * 1000)
        .unwrap_or(u64::MAX);
    assert!(waiting.wake() == Wake::At(expected));
    if probe < expected {
        assert_eq!(
            waiting.observe(probe, DestinationEvent::Tick),
            DestinationAction::Ignore
        );
        assert_eq!(waiting.wake(), Wake::At(expected));
    }
    assert_eq!(
        waiting.observe(expected, DestinationEvent::Tick),
        DestinationAction::Fallback
    );
    assert_eq!(waiting.wake(), Wake::Idle);
    assert_eq!(
        waiting.observe(kani::any(), DestinationEvent::Choice),
        DestinationAction::Ignore
    );
    kani::cover!(now <= probe && probe < expected);
    kani::cover!(expected == u64::MAX && now < expected);
    kani::cover!(seconds == 0);
}

#[kani::proof]
#[kani::unwind(2)]
fn dial_forks_change_only_at_their_wake() {
    let now: u64 = kani::any();
    let probe: u64 = kani::any();
    let token = DialToken::new(kani::any(), kani::any());
    let timeout: Option<u32> = kani::any();
    match DialFork::new(token, kani::any(), now, timeout) {
        Ok(mut fork) => {
            let dialing = fork;
            match fork.wake() {
                Wake::At(deadline) => {
                    assert!(timeout.is_some());
                    if probe < deadline {
                        let decision = fork.tick(probe);
                        assert!(decision.release == 0);
                        assert!(decision.outcome == DialForkOutcome::Pending);
                        assert!(fork == dialing);
                    }
                    assert!(fork.tick(deadline).outcome == DialForkOutcome::Continue);
                    assert!(fork.wake() == Wake::Idle);
                    kani::cover!(probe < deadline);
                }
                Wake::Idle => {
                    assert!(timeout.is_none());
                    assert!(fork.tick(probe).release == 0);
                    assert!(fork == dialing);
                }
                Wake::Now => assert!(false, "a dial fork asked for the current turn"),
            }
        }
        Err(error) => {
            assert!(error == DialForkError::Capacity || error == DialForkError::Clock);
        }
    }
    kani::cover!(timeout.is_none());
}

#[kani::proof]
#[kani::unwind(5)]
fn a_destination_decision_absorbs_every_later_event() {
    let now: u64 = kani::any();
    let elapsed: u64 = kani::any();
    let seconds: u16 = kani::any();
    let mut waiting = DestinationWait::new(now, seconds);
    let at = now.saturating_add(elapsed);
    let event = match kani::any::<u8>() {
        0 => DestinationEvent::Choice,
        1 => DestinationEvent::Disconnected,
        _ => DestinationEvent::Cancelled,
    };
    let action = waiting.observe(at, event);
    let before = elapsed < u64::from(seconds) * 1000 && at < u64::MAX;
    let expected = match event {
        DestinationEvent::Choice if before => DestinationAction::Accept,
        DestinationEvent::Choice | DestinationEvent::Disconnected => DestinationAction::Fallback,
        DestinationEvent::Cancelled | DestinationEvent::Tick => DestinationAction::Ignore,
    };
    assert!(action == expected);
    assert_eq!(waiting.wake(), Wake::Idle);
    for next in [
        DestinationEvent::Tick,
        DestinationEvent::Choice,
        DestinationEvent::Disconnected,
        DestinationEvent::Cancelled,
    ] {
        assert!(waiting.observe(kani::any(), next) == DestinationAction::Ignore);
        assert_eq!(waiting.wake(), Wake::Idle);
    }
    kani::cover!(action == DestinationAction::Accept);
    kani::cover!(action == DestinationAction::Fallback && before);
    kani::cover!(action == DestinationAction::Ignore && !before);
}

fn destination_event() -> DestinationEvent {
    match kani::any::<u8>() {
        0 => DestinationEvent::Tick,
        1 => DestinationEvent::Choice,
        2 => DestinationEvent::Disconnected,
        _ => DestinationEvent::Cancelled,
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn a_queued_fallback_survives_reconnects_until_dispatch_or_cancellation() {
    let start: u64 = kani::any();
    let seconds: u16 = kani::any();
    let deadline = start.saturating_add(u64::from(seconds) * 1000);
    let mut wait = DestinationWait::new(start, seconds);
    assert_eq!(wait.wake(), Wake::At(deadline));
    assert!(!wait.fallback_queued());

    let first: u64 = kani::any();
    let online: bool = kani::any();
    let due = !online || first >= deadline;
    assert_eq!(wait.queue_fallback_if_due(first, online), due);
    assert_eq!(wait.fallback_queued(), due);
    assert_eq!(
        wait.wake(),
        if due { Wake::Now } else { Wake::At(deadline) }
    );

    let retry: u64 = kani::any();
    let connected: bool = kani::any();
    let queued = due || !connected || retry >= deadline;
    assert_eq!(wait.queue_fallback_if_due(retry, connected), queued);
    assert_eq!(wait.fallback_queued(), queued);
    assert_eq!(
        wait.wake(),
        if queued {
            Wake::Now
        } else {
            Wake::At(deadline)
        }
    );

    let at: u64 = kani::any();
    let event = destination_event();
    let action = wait.observe(at, event);
    let expected = match event {
        DestinationEvent::Cancelled => DestinationAction::Ignore,
        DestinationEvent::Tick if !queued && at < deadline => DestinationAction::Ignore,
        DestinationEvent::Choice if !queued && at < deadline => DestinationAction::Accept,
        DestinationEvent::Tick | DestinationEvent::Choice | DestinationEvent::Disconnected => {
            DestinationAction::Fallback
        }
    };
    assert_eq!(action, expected);
    assert!(!wait.fallback_queued());
    if event == DestinationEvent::Tick && !queued && at < deadline {
        assert_eq!(wait.wake(), Wake::At(deadline));
    } else {
        assert_eq!(wait.wake(), Wake::Idle);
        assert!(!wait.queue_fallback_if_due(kani::any(), kani::any()));
        assert_eq!(
            wait.observe(kani::any(), destination_event()),
            DestinationAction::Ignore
        );
        assert_eq!(wait.wake(), Wake::Idle);
    }
    kani::cover!(
        !online
            && start < first
            && first < retry
            && retry < at
            && at < deadline
            && connected
            && event == DestinationEvent::Choice
    );
    kani::cover!(
        online
            && !due
            && retry == deadline
            && connected
            && at > retry
            && event == DestinationEvent::Tick
    );
    kani::cover!(queued && event == DestinationEvent::Cancelled);
    kani::cover!(
        first == u64::MAX
            && deadline == first
            && due
            && connected
            && action == DestinationAction::Fallback
    );
    kani::cover!(!queued && action == DestinationAction::Accept);
    kani::cover!(!queued && wait.wake() == Wake::At(deadline));
}

#[kani::proof]
#[kani::unwind(3)]
fn digit_sequences_change_only_at_their_wake() {
    let now: u64 = kani::any();
    let probe: u64 = kani::any();
    let before: u32 = kani::any();
    let Ok(timing) = DtmfTiming::new(before, kani::any(), kani::any(), kani::any()) else {
        return;
    };
    let single: bool = kani::any();
    let sequence: &[DtmfDigit] = if single {
        &[DtmfDigit::One]
    } else {
        &[DtmfDigit::One, DtmfDigit::Two]
    };
    let Ok(mut digits) = DtmfSequence::new(sequence, timing) else {
        assert!(false, "digit sequence construction failed");
        return;
    };
    assert!(digits.wake() == Wake::Now);
    match digits.advance(now) {
        Ok(first) => {
            assert!(first.is_some() == (before == 0));
            let completing = single && first.is_some();
            let Wake::At(deadline) = digits.wake() else {
                assert!(false, "an armed digit sequence reported no instant");
                return;
            };
            let mut armed = digits;
            if probe < deadline {
                assert!(digits.advance(probe) == Ok(None));
                assert!(digits.unchanged_from(&armed));
            }
            let reached = digits.advance(deadline);
            assert!(reached == armed.advance(deadline));
            assert!(digits.wake() == armed.wake());
            assert!(digits.finished() == armed.finished());
            if completing {
                assert!(reached == Ok(None));
                assert!(digits.finished());
                assert!(digits.wake() == Wake::Idle);
            }
            kani::cover!(probe < deadline && completing);
            kani::cover!(probe < deadline && !completing);
            kani::cover!(before == 0);
        }
        Err(error) => assert!(error == DtmfError::Clock),
    }
}

#[kani::proof]
#[kani::unwind(8)]
fn media_release_follows_every_teardown_step() {
    use crate::{CallHandle, CallTable, TeardownStep};
    let key = CallHandle::new(1 + u64::from(kani::any::<u8>()) * 64);
    let mut table = CallTable::<1>::new();
    assert!(table.admit(key));
    let Some(mut cleanup) = table.teardown(key) else {
        assert!(false, "missing teardown");
        return;
    };
    let expected = [
        TeardownStep::Admissions,
        TeardownStep::Participants,
        TeardownStep::Recordings,
        TeardownStep::Dial,
        TeardownStep::Media,
    ];
    let prefix = usize::from(kani::any::<u8>()) % (expected.len() + 1);
    for step in expected.iter().take(prefix) {
        assert!(!table.acknowledge(key));
        assert!(cleanup.next() == Some(*step));
    }
    assert!(table.await_media(cleanup) == (prefix == expected.len()));
    assert!(table.acknowledge(key) == (prefix == expected.len()));
    kani::cover!(prefix == 0);
    kani::cover!(prefix == expected.len());
}

#[kani::proof]
#[kani::unwind(8)]
fn a_call_generation_releases_its_slot_once() {
    use crate::{CallHandle, CallTable};
    let key = CallHandle::new(1 + u64::from(kani::any::<u8>()) * 64);
    let mut table = CallTable::<1>::new();
    assert!(table.admit(key));
    let Some(mut cleanup) = table.teardown(key) else {
        assert!(false, "missing teardown");
        return;
    };
    assert!(table.teardown(key).is_none());
    for _step in cleanup.by_ref() {}
    assert!(table.await_media(cleanup));
    assert!(!table.admit(key));
    let released = table.acknowledge(key);
    assert!(released);
    assert!(!table.acknowledge(key));
    assert!(!table.admit(key));
    kani::cover!(released);
}

#[kani::proof]
#[kani::unwind(8)]
fn stale_media_notices_preserve_the_reused_slot() {
    use crate::{CallHandle, CallTable};
    let generation = 1 + u64::from(kani::any::<u8>()) * 64;
    let old = CallHandle::new(generation);
    let new = CallHandle::new(generation + 64);
    let mut table = CallTable::<1>::new();
    assert!(table.admit(old));
    let Some(mut cleanup) = table.teardown(old) else {
        assert!(false, "missing old teardown");
        return;
    };
    for _step in cleanup.by_ref() {}
    assert!(table.await_media(cleanup));
    assert!(table.acknowledge(old));
    assert!(table.admit(new));
    assert!(table.teardown(old).is_none());
    assert!(!table.acknowledge(old));
    let Some(mut cleanup) = table.teardown(new) else {
        assert!(false, "missing replacement teardown");
        return;
    };
    for _step in cleanup.by_ref() {}
    assert!(table.await_media(cleanup));
    assert!(!table.acknowledge(old));
    let released = table.acknowledge(new);
    assert!(released);
    kani::cover!(released);
}

#[kani::proof]
#[kani::unwind(2)]
fn dial_capacity_and_clock_determine_initial_ownership() {
    let token = DialToken::new(kani::any(), kani::any());
    let count: u8 = kani::any();
    let now: u64 = kani::any();
    let timeout: Option<u32> = kani::any();
    let fork = DialFork::new(token, count, now, timeout);
    let capacity = (1..=16).contains(&count);
    let overflow = timeout.is_some_and(|delay| u64::from(delay) > u64::MAX - now);
    if !capacity {
        assert_eq!(fork, Err(DialForkError::Capacity));
    } else if overflow {
        assert_eq!(fork, Err(DialForkError::Clock));
    } else {
        let deadline = timeout.map(|delay| now + u64::from(delay));
        let pending = ((1_u32 << count) - 1) as u16;
        let expected =
            DialFork::proof_state(token, count, deadline, DialForkState::Dialing { pending });
        assert!(fork == Ok(expected));
        assert_eq!(expected.wake(), deadline.map_or(Wake::Idle, Wake::At));
    }
    kani::cover!(!capacity && overflow);
    kani::cover!(count == 0);
    kani::cover!(capacity && overflow);
    kani::cover!(count == 16 && timeout.is_none());
    kani::cover!(count == 1 && timeout == Some(0) && now == u64::MAX);
}

#[derive(Clone, Copy, kani::Arbitrary)]
enum DialPhase {
    Dialing,
    Bridged,
    Ended,
}

fn arbitrary_dial_state(count: u8) -> DialForkState {
    match kani::any::<DialPhase>() {
        DialPhase::Dialing => {
            let mask = ((1_u32 << count) - 1) as u16;
            let pending = kani::any::<u16>() & mask;
            DialForkState::Dialing {
                pending: pending.max(1),
            }
        }
        DialPhase::Bridged => DialForkState::Bridged {
            winner: kani::any::<u8>() % count,
        },
        DialPhase::Ended => DialForkState::Ended,
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn dial_replies_cannot_cross_calls_or_destinations() {
    let generation: u64 = kani::any();
    let sequence: u64 = kani::any();
    let other_call: u64 = kani::any();
    let other_dial: u64 = kani::any();
    let token = DialToken::new(generation, sequence);
    let reply = DialToken::new(other_call, other_dial);
    let count = 1 + kani::any::<u8>() % 16;
    let branch: u8 = kani::any();
    let now: u64 = kani::any();
    let state = arbitrary_dial_state(count);
    let mut fork = DialFork::proof_state(token, count, kani::any(), state);
    let before = fork;
    let answered = fork.answer(reply, branch, now);
    let mut failure = before;
    let failed = failure.failed(reply, branch, now);
    if generation != other_call || sequence != other_dial || branch >= count {
        let reason = if generation != other_call || sequence != other_dial {
            DialForkError::Stale
        } else {
            DialForkError::Branch
        };
        assert_eq!(answered, Err(reason));
        assert_eq!(failed, Err(reason));
        assert_eq!(fork, before);
        assert_eq!(failure, before);
    } else {
        assert!(answered.is_ok() && failed.is_ok());
    }
    kani::cover!(generation != other_call && sequence == other_dial && branch < count);
    kani::cover!(generation == other_call && sequence != other_dial && branch < count);
    kani::cover!(reply == token && branch == count);
    kani::cover!(reply == token && branch == 15 && answered.is_ok());
}

#[derive(Clone, Copy, PartialEq, Eq, kani::Arbitrary)]
enum DialStep {
    Answer,
    Failure,
    Tick,
    Cancel,
}

fn owned_phones(state: DialForkState) -> u16 {
    match state {
        DialForkState::Dialing { pending } => pending,
        DialForkState::Bridged { winner } => 1 << winner,
        DialForkState::Ended => 0,
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn dial_steps_decide_once_and_release_exactly_the_other_phones() {
    let token = DialToken::new(kani::any(), kani::any());
    let count = 1 + kani::any::<u8>() % 16;
    let branch = kani::any::<u8>() % count;
    let bit = 1_u16 << branch;
    let state = arbitrary_dial_state(count);
    let deadline: Option<u64> = kani::any();
    let now: u64 = kani::any();
    let mut fork = DialFork::proof_state(token, count, deadline, state);
    let step: DialStep = kani::any();
    let decision = match step {
        DialStep::Answer => fork.answer(token, branch, now),
        DialStep::Failure => fork.failed(token, branch, now),
        DialStep::Cancel => Ok(fork.cancel()),
        DialStep::Tick => Ok(fork.tick(now)),
    };

    let owned = owned_phones(state);
    let dialing = matches!(state, DialForkState::Dialing { .. });
    let reply = matches!(step, DialStep::Answer | DialStep::Failure);
    let expires = dialing && deadline.is_some_and(|limit| now >= limit);
    let loses_last = step == DialStep::Failure && owned == bit;
    let (after, outcome) = if step == DialStep::Cancel && owned != 0 {
        (DialForkState::Ended, DialForkOutcome::End)
    } else if expires || (dialing && loses_last) {
        (DialForkState::Ended, DialForkOutcome::Continue)
    } else if loses_last {
        (DialForkState::Ended, DialForkOutcome::End)
    } else if dialing && owned & bit != 0 && step == DialStep::Answer {
        (
            DialForkState::Bridged { winner: branch },
            DialForkOutcome::Connect { winner: branch },
        )
    } else if dialing && step == DialStep::Failure {
        (
            DialForkState::Dialing {
                pending: owned & !bit,
            },
            DialForkOutcome::Pending,
        )
    } else {
        (state, DialForkOutcome::Pending)
    };
    let retained = owned_phones(after);
    let observed = if reply { bit } else { 0 };
    let release = (owned | observed) & !retained;
    assert!(decision == Ok(DialForkDecision { release, outcome }));
    assert_eq!(fork, DialFork::proof_state(token, count, deadline, after));
    assert_eq!(retained & !owned, 0);
    assert_eq!(retained & release, 0);
    assert_eq!(retained == 0, after == DialForkState::Ended);
    let waiting = matches!(after, DialForkState::Dialing { .. });
    let expected = if waiting {
        deadline.map_or(Wake::Idle, Wake::At)
    } else {
        Wake::Idle
    };
    assert_eq!(fork.wake(), expected);

    kani::cover!(owned == u16::MAX && retained == 0x8000 && release == 0x7fff);
    kani::cover!(dialing && owned & bit == 0 && step == DialStep::Answer && waiting);
    kani::cover!(dialing && deadline == Some(now) && step == DialStep::Answer && retained == 0);
    kani::cover!(dialing && loses_last && !expires);
    kani::cover!(step == DialStep::Cancel && dialing && release == 0x8081);
    kani::cover!(state == DialForkState::Bridged { winner: branch } && step == DialStep::Answer);
    kani::cover!(
        matches!(state, DialForkState::Bridged { .. }) && step == DialStep::Answer && release != 0
    );
    kani::cover!(!dialing && loses_last);
    kani::cover!(state == DialForkState::Ended && step == DialStep::Answer);
}

fn dial_failure(rank: u8) -> DialFailure {
    match rank {
        0 => DialFailure::Unavailable,
        1 => DialFailure::Congestion,
        2 => DialFailure::Busy,
        _ => DialFailure::NoAnswer,
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn branch_failures_have_an_order_independent_outcome() {
    let a: u8 = kani::any();
    let b: u8 = kani::any();
    let c: u8 = kani::any();
    let x = dial_failure(a);
    let y = dial_failure(b);
    let z = dial_failure(c);
    assert_eq!(x.combine(y), dial_failure(a.max(b)));
    assert_eq!(x.combine(x), x);
    assert!(x.combine(y) == y.combine(x));
    assert!(x.combine(y).combine(z) == x.combine(y.combine(z)));
    kani::cover!(x == DialFailure::Busy && y == DialFailure::Congestion);
    kani::cover!(x == DialFailure::Busy && z == DialFailure::NoAnswer);
}

#[kani::proof]
#[kani::unwind(12)]
fn terminal_release_is_absorbing() {
    let generation: u64 = kani::any();
    let transition_mode: bool = kani::any();
    let event = kani::any::<Terminal>().event();
    let direction = kani::any::<SymbolicPeerDirection>().value();
    let initial = if transition_mode {
        Call::outgoing(generation)
    } else {
        let Ok(call) = Call::outgoing(generation).with_peer_direction(direction) else {
            assert!(false, "symbolic peer direction failed");
            return;
        };
        call.apply(event).call()
    };
    let mut call = initial;
    for operation in kani::any::<[Input; 4]>() {
        call = input(call, operation);
        if !transition_mode {
            assert!(call == initial);
        }
    }
    let (released, prior_direction) = if transition_mode {
        let before = call.state();
        let media_before = call.media();
        kani::cover!(before == CallState::Down);
        kani::cover!(before == CallState::Ringing);
        kani::cover!(before == CallState::Up);
        kani::cover!(before == CallState::Ended);
        kani::cover!(media_before == MediaState::Early);
        kani::cover!(
            call.bridge().is_some()
                && media_before == MediaState::Held
                && call.peer_direction() == PeerMediaDirection::Inactive
        );
        kani::cover!(
            call.bridge().is_some()
                && call.connection_claim() == ConnectionClaim::Claimed
                && call.media_connection() == MediaConnection::Connected
        );
        (call.apply(event).call(), call.peer_direction())
    } else {
        assert!(call.connect_media().transition() == Transition::Ignore);
        kani::cover!(
            direction == PeerMediaDirection::SendOnly
                && event == CallEvent::Timeout
                && generation == u64::MAX
        );
        (initial, direction)
    };
    assert!(released.generation() == generation);
    assert!(released.state() == CallState::Ended);
    assert!(released.media() == MediaState::Released);
    assert!(released.media_connection() == MediaConnection::Released);
    assert!(released.connection_claim() == ConnectionClaim::Released);
    assert!(released.mute == AudioGate::Closed);
    assert!(released.audio_gate() == AudioGate::Closed);
    assert!(released.generated_audio_gate() == AudioGate::Closed);
    assert!(released.bridge().is_none());
    assert!(released.peer_direction() == prior_direction);
    let Ok(canonical) = Call::outgoing(generation).with_peer_direction(prior_direction) else {
        assert!(false, "canonical peer direction failed");
        return;
    };
    assert!(released == canonical.apply(event).call());
    kani::cover!(transition_mode);
    kani::cover!(!transition_mode);
}
