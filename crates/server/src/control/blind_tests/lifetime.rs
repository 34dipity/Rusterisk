use super::support::Pair;
use crate::{CallKey, ControlError, Effect, Milestone, Outcome, Signal};
use rusterisk_api::ChannelState;
use rusterisk_core::TransferToken;
use rusterisk_sip::{ReferFailure, ReferProgress};

fn begin(pair: &mut Pair) -> Result<(TransferToken, CallKey), ControlError> {
    let refer = pair.request("200")?;
    let transferred = pair.control.signal_at(
        Signal::BlindTransferRequested {
            key: pair.source.clone(),
            refer,
        },
        "transfer",
        10,
    )?;
    let token = transferred
        .effects
        .iter()
        .find_map(|effect| {
            if let Effect::ReferProgress {
                token,
                progress: ReferProgress::Trying,
                ..
            } = effect
            {
                Some(*token)
            } else {
                None
            }
        })
        .ok_or(ControlError::Invalid("Missing transfer admission"))?;
    let target = transferred
        .effects
        .iter()
        .find_map(|effect| {
            if let Effect::Start { key, .. } = effect {
                Some(key.clone())
            } else {
                None
            }
        })
        .ok_or(ControlError::Invalid("Missing transfer target"))?;
    Ok((token, target))
}

fn final_progress(outcome: &Outcome) -> Vec<(TransferToken, ReferProgress)> {
    outcome
        .effects
        .iter()
        .filter_map(|effect| {
            if let Effect::ReferProgress {
                token,
                progress: progress @ (ReferProgress::Answered | ReferProgress::Failed(_)),
                ..
            } = effect
            {
                Some((*token, *progress))
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn target_failures_finish_once_and_restore_both_original_calls() -> Result<(), ControlError> {
    for (cause, expected) in [
        (17, ReferFailure::Busy),
        (19, ReferFailure::Timeout),
        (34, ReferFailure::Unavailable),
    ] {
        let mut pair = Pair::new()?;
        let (token, target) = begin(&mut pair)?;
        let failed = pair.control.signal_at(
            Signal::Terminated {
                key: target.clone(),
                cause,
            },
            "target failure",
            11,
        )?;
        assert_eq!(
            final_progress(&failed),
            [(token, ReferProgress::Failed(expected))]
        );
        assert_eq!(
            pair.control.channel(&pair.survivor.id)?.state,
            ChannelState::Up
        );
        assert!(failed.effects.iter().any(|effect| matches!(effect,Effect::DialBridge{parent,peer:Some(peer),generation} if parent==&pair.source && peer==&pair.survivor && *generation!=pair.bridge)));
        assert_eq!(
            pair.control.channel(&pair.source.id)?.state,
            ChannelState::Up
        );
        let late = pair.control.signal_at(
            Signal::Milestone {
                key: target,
                milestone: Milestone::Answered,
            },
            "late answer",
            13,
        )?;
        assert!(final_progress(&late).is_empty());
        assert!(!late
            .effects
            .iter()
            .any(|effect| matches!(effect, Effect::DialBridge { .. })));
    }
    Ok(())
}

#[test]
fn a_transfer_that_runs_out_of_slots_while_forwarding_restores_the_conversation(
) -> Result<(), ControlError> {
    let mut pair = Pair::with_routes(
        3,
        r#"
busy = "600"
[extensions.201]
password = "first"
[extensions.202]
password = "second"
[groups.600]
members = ["201", "202"]
"#,
    )?;
    let (token, target) = begin(&mut pair)?;
    let failed = pair.control.signal_at(
        Signal::Terminated {
            key: target,
            cause: 17,
        },
        "busy",
        11,
    )?;
    assert_eq!(pair.control.call_slots().capacity_refusals, 1);
    assert_eq!(
        final_progress(&failed),
        [(token, ReferProgress::Failed(ReferFailure::Unavailable))]
    );
    for phone in [&pair.source, &pair.survivor] {
        assert_eq!(pair.control.channel(&phone.id)?.state, ChannelState::Up);
    }
    assert!(failed.effects.iter().any(|effect| matches!(
        effect,
        Effect::DialBridge { parent, peer: Some(peer), generation }
            if parent == &pair.source && peer == &pair.survivor && *generation != pair.bridge
    )));
    Ok(())
}

#[test]
fn target_deadlines_report_timeout_and_release_only_the_target() -> Result<(), ControlError> {
    let mut pair = Pair::new()?;
    let (token, target) = begin(&mut pair)?;
    let pending = pair
        .control
        .tick_numbers(5009, "before deadline", usize::MAX)?;
    assert!(pending.effects.is_empty());
    let expired = pair.control.tick_numbers(5010, "deadline", usize::MAX)?;
    assert_eq!(
        final_progress(&expired),
        [(token, ReferProgress::Failed(ReferFailure::Timeout))]
    );
    assert!(expired
        .effects
        .iter()
        .any(|effect| matches!(effect, Effect::Release{key} if *key==target)));
    assert!(pair.control.channel(&target.id).is_err());
    for leg in [&pair.source, &pair.survivor] {
        assert_eq!(pair.control.channel(&leg.id)?.state, ChannelState::Up);
    }
    let repeated = pair
        .control
        .tick_numbers(5011, "expired again", usize::MAX)?;
    assert!(final_progress(&repeated).is_empty());
    Ok(())
}

#[test]
fn survivor_cancellation_releases_the_target_and_absorbs_late_answers() -> Result<(), ControlError>
{
    let mut pair = Pair::new()?;
    let (token, target) = begin(&mut pair)?;
    let cancelled = pair
        .control
        .end_at(&pair.survivor.id, "cancelled", 16, 11)?;
    assert_eq!(
        final_progress(&cancelled),
        [(token, ReferProgress::Failed(ReferFailure::Cancelled))]
    );
    assert!(cancelled
        .effects
        .iter()
        .any(|effect| matches!(effect, Effect::Release { key } if key == &target)));
    let late = pair.control.signal_at(
        Signal::Milestone {
            key: target,
            milestone: Milestone::Answered,
        },
        "late answer",
        12,
    )?;
    assert!(final_progress(&late).is_empty());
    assert!(!late
        .effects
        .iter()
        .any(|effect| matches!(effect, Effect::DialBridge { .. })));
    let stopped = pair.control.shutdown("shutdown")?;
    assert!(stopped.effects.is_empty());
    Ok(())
}
