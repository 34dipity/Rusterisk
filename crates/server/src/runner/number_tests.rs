use super::Runner;
use crate::{CallKey, ControlError, Controller, Effect, IncomingCall, Milestone, Signal};
use rusterisk_config::Config;
use rusterisk_sip::{ReferFailure, ReferProgress};

pub(super) const OFFICE: &str = r#"
[extensions.101]
password = "sample-a"
[extensions.102]
password = "sample-b"
[extensions.103]
password = "sample-c"
[groups.600]
members = ["101", "102"]
busy = "103"
no_answer = "103"
[trunks.gateway]
username = "line"
password = "line-pass"
contact = "sip:line@127.0.0.1:5070"
[applications.reception]
password = "app-pass"
destinations = ["102", "103", "901"]
originate_from = ["101"]
[[routes]]
from = ["gateway"]
number = "5550100"
application = "reception"
destination = "600"
[[routes]]
from = ["gateway"]
number = "5550101"
destination = "600"
[[routes]]
from = ["101"]
number = "901"
trunk = "gateway"
send = "5551200"
"#;

pub(super) fn office() -> Result<Runner, ControlError> {
    let config = Config::from_toml(OFFICE).map_err(ControlError::Configuration)?;
    let (_controller, runner, _effects) = Controller::new(config, 16);
    Ok(runner.compose())
}

pub(super) fn call(source: &str, number: &str) -> Result<IncomingCall, ControlError> {
    Ok(IncomingCall {
        id: "incoming".to_string().try_into()?,
        endpoint: source.into(),
        caller: "101".into(),
        extension: number.into(),
    })
}

pub(super) fn starts(runner: &mut Runner) -> Vec<(CallKey, String)> {
    let mut invitations = Vec::new();
    while let Some(effect) = runner.take_effect() {
        if let Effect::Start { key, endpoint, .. } = effect {
            invitations.push((key, endpoint));
        }
    }
    invitations
}

#[test]
fn displayed_identity_and_context_never_grant_a_trunk_route() -> Result<(), ControlError> {
    let mut runner = office()?;
    assert!(matches!(
        runner.incoming_call(call("102", "901")?, 0)?,
        Err(ControlError::NotFound(_))
    ));
    assert!(runner.take_effect().is_none());
    assert_eq!(runner.control.call_slots().active, 0);
    runner.incoming_call(call("101", "901")?, 0)??;
    let invitations = starts(&mut runner);
    assert_eq!(invitations.len(), 1);
    assert_eq!(invitations[0].1, "5551200@gateway");
    Ok(())
}

#[test]
fn a_number_prefix_serves_calls_transfers_and_diagnosis() -> Result<(), ControlError> {
    const OUTSIDE: &str = "0312345678";
    let settings =
        OFFICE.to_owned() + "[[routes]]\nfrom = [\"101\"]\nprefix = \"0\"\ntrunk = \"gateway\"\n";
    let config = Config::from_toml(&settings).map_err(ControlError::Configuration)?;
    let office = || Controller::new(config.clone(), 16).1.compose();
    let mut runner = office();
    assert!(matches!(
        runner.incoming_call(call("102", OUTSIDE)?, 0)?,
        Err(ControlError::NotFound(_))
    ));
    assert!(runner.take_effect().is_none());
    runner.incoming_call(call("101", OUTSIDE)?, 0)??;
    let expected = format!("{OUTSIDE}@gateway");
    assert_eq!(starts(&mut runner)[0].1, expected);

    let mut runner = office();
    let (source, _) = answered_pair(&mut runner)?;
    transfer(&mut runner, &source, OUTSIDE)?;
    assert_eq!(starts(&mut runner)[0].1, expected);

    let diagnosis = runner
        .control
        .diagnose_extension("101".into(), OUTSIDE.into())?;
    assert_eq!(
        diagnosis.destinations[0].endpoint.as_deref(),
        Some("gateway")
    );
    Ok(())
}

#[test]
fn a_local_call_bridges_the_answer_and_releases_both_legs() -> Result<(), ControlError> {
    let mut runner = office()?;
    let parent = runner.incoming_call(call("101", "102")?, 0)??;
    let invitations = starts(&mut runner);
    assert_eq!(invitations.len(), 1);
    let (peer, target) = &invitations[0];
    assert_eq!(target, "102");
    runner.apply_signal(
        Signal::Milestone {
            key: peer.clone(),
            milestone: Milestone::Answered,
        },
        1,
    )?;
    assert!(matches!(runner.take_effect(), Some(Effect::Answer { key }) if key == parent));
    runner.apply_signal(
        Signal::Milestone {
            key: parent.clone(),
            milestone: Milestone::Answered,
        },
        2,
    )?;
    assert!(
        matches!(runner.take_effect(), Some(Effect::DialBridge { peer: Some(other), .. }) if other == *peer)
    );
    runner.apply_signal(
        Signal::Terminated {
            key: parent,
            cause: 16,
        },
        3,
    )?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn a_pending_forward_can_expire_back_to_the_original_pair() -> Result<(), ControlError> {
    let config = Config::from_toml(OFFICE).map_err(ControlError::Configuration)?;
    let mut runner = Controller::new(config, 4).1.compose();
    let (source, peer) = answered_pair(&mut runner)?;
    transfer(&mut runner, &source, "600")?;
    let group = starts(&mut runner);
    assert_eq!(group.len(), 2);
    runner.settle(15_003)?;
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(30_003));
    assert_eq!(runner.control.call_slots().awaiting_release, 2);
    assert_eq!(runner.control.call_slots().active, 2);

    runner.settle(30_003)?;
    assert_transfer(
        &mut runner,
        &source,
        &peer,
        ReferProgress::Failed(ReferFailure::Unavailable),
    );
    for (key, _) in group {
        runner.apply_signal(Signal::MediaReleased { key }, 30_004)?;
    }
    runner.settle(30_004)?;
    assert_eq!(runner.control.call_slots().active, 2);
    assert_eq!(runner.control.call_slots().awaiting_release, 0);
    assert!(runner.take_effect().is_none());
    assert!(runner.control.has_channel(&source));
    assert!(runner.control.has_channel(&peer));
    runner.apply_signal(
        Signal::Terminated {
            key: peer,
            cause: 16,
        },
        30_005,
    )?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn route_diagnosis_uses_the_same_source_number_and_permissions_as_calls() -> Result<(), ControlError>
{
    let runner = office()?;
    let targets = |source: &str, number: &str| -> Result<Vec<String>, ControlError> {
        let report = runner
            .control
            .diagnose_extension(source.into(), number.into())?;
        Ok(report
            .destinations
            .into_iter()
            .filter_map(|target| target.endpoint)
            .collect())
    };
    assert_eq!(targets("gateway", "5550101")?, ["101", "102"]);
    assert_eq!(targets("101", "901")?, ["gateway"]);
    assert_eq!(targets("101", "103")?, ["103"]);
    assert!(targets("102", "901")?.is_empty());
    assert_eq!(
        runner
            .control
            .diagnose_extension("gateway".into(), "5550100".into())?
            .application
            .as_deref(),
        Some("reception")
    );
    Ok(())
}

#[tokio::test]
async fn idle_waits_for_each_media_release_after_both_phones_disconnect() -> Result<(), ControlError>
{
    use futures_util::FutureExt;
    let config = Config::from_toml(OFFICE).map_err(ControlError::Configuration)?;
    let (controller, runner, _effects) = Controller::new(config, 16);
    let mut runner = runner.compose();
    let (source, peer) = answered_pair(&mut runner)?;
    assert!(controller.wait_until_idle().now_or_never().is_none());
    runner.apply_signal(
        Signal::Terminated {
            key: peer.clone(),
            cause: 16,
        },
        4,
    )?;
    assert_eq!(runner.control.call_slots().active, 0);
    runner.apply_signal(Signal::MediaReleased { key: peer }, 5)?;
    assert!(controller.wait_until_idle().now_or_never().is_none());
    runner.apply_signal(Signal::MediaReleased { key: source }, 6)?;
    assert!(matches!(
        controller.wait_until_idle().now_or_never(),
        Some(Ok(()))
    ));
    Ok(())
}

#[test]
fn a_transfer_to_reception_follows_the_forwarded_answer() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (source, _) = answered_pair(&mut runner)?;
    transfer(&mut runner, &source, "600")?;
    let group = starts(&mut runner);
    assert_eq!(group.len(), 2);
    for (key, _) in group {
        runner.apply_signal(Signal::Terminated { key, cause: 17 }, 4)?;
    }
    let target = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing fallback"))?
        .0;
    runner.apply_signal(
        Signal::Milestone {
            key: target,
            milestone: Milestone::Answered,
        },
        5,
    )?;
    assert!(!runner.control.has_channel(&source));
    let mut answered = 0;
    while let Some(effect) = runner.take_effect() {
        if let Effect::ReferProgress {
            progress: ReferProgress::Answered,
            ..
        } = effect
        {
            answered += 1;
        }
    }
    assert_eq!(answered, 1);
    Ok(())
}

#[test]
fn transfer_timeout_after_source_departure_keeps_the_failure_reason() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (source, _) = answered_pair(&mut runner)?;
    transfer(&mut runner, &source, "103")?;
    assert_eq!(starts(&mut runner).len(), 1);
    runner.apply_signal(
        Signal::Terminated {
            key: source,
            cause: 16,
        },
        4,
    )?;
    assert_eq!(runner.control.call_slots().active, 2);
    runner.settle(15_003)?;
    let mut progress = Vec::new();
    while let Some(effect) = runner.take_effect() {
        if let Effect::ReferProgress {
            progress: event, ..
        } = effect
        {
            progress.push(event);
        }
    }
    assert_eq!(progress, [ReferProgress::Failed(ReferFailure::Timeout)]);
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn the_transferee_hanging_up_cancels_the_target_and_ends_the_source() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (source, peer) = answered_pair(&mut runner)?;
    transfer(&mut runner, &source, "103")?;
    let target = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing transfer target"))?
        .0;
    runner.apply_signal(
        Signal::Terminated {
            key: peer.clone(),
            cause: 16,
        },
        4,
    )?;
    assert_eq!(runner.control.call_slots().active, 0);
    let mut released = Vec::new();
    let mut cancelled = 0;
    while let Some(effect) = runner.take_effect() {
        if let Effect::Release { key } = effect {
            released.push(key);
        } else if let Effect::ReferProgress {
            progress: ReferProgress::Failed(ReferFailure::Cancelled),
            ..
        } = effect
        {
            cancelled += 1;
        }
    }
    assert_eq!(released.len(), 3);
    for key in [peer, target, source] {
        assert!(released.contains(&key));
    }
    assert_eq!(cancelled, 1);
    Ok(())
}

#[test]
fn only_the_transfer_target_answer_releases_the_source() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (source, peer) = answered_pair(&mut runner)?;
    transfer(&mut runner, &source, "103")?;
    let target = starts(&mut runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing transfer target"))?
        .0;
    assert_eq!(runner.control.call_slots().active, 3);
    runner.apply_signal(
        Signal::Milestone {
            key: target.clone(),
            milestone: Milestone::Answered,
        },
        4,
    )?;
    assert_eq!(runner.control.call_slots().active, 2);
    assert!(!runner.control.has_channel(&source));
    assert_transfer(&mut runner, &peer, &target, ReferProgress::Answered);
    runner.apply_signal(
        Signal::Terminated {
            key: target,
            cause: 16,
        },
        5,
    )?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

fn assert_transfer(runner: &mut Runner, parent: &CallKey, peer: &CallKey, expected: ReferProgress) {
    let mut connected = 0;
    let mut progress = Vec::new();
    while let Some(effect) = runner.take_effect() {
        if let Effect::DialBridge {
            parent: key,
            peer: Some(other),
            ..
        } = effect
        {
            assert_eq!(&key, parent);
            assert_eq!(&other, peer);
            connected += 1;
        } else if let Effect::ReferProgress {
            progress: event, ..
        } = effect
        {
            progress.push(event);
        }
    }
    assert_eq!(connected, 1);
    assert_eq!(progress, [expected]);
}

fn answered_pair(runner: &mut Runner) -> Result<(CallKey, CallKey), ControlError> {
    let parent = runner.incoming_call(call("101", "102")?, 0)??;
    let peer = starts(runner)
        .pop()
        .ok_or(ControlError::Invalid("Missing peer"))?
        .0;
    for key in [&peer, &parent] {
        runner.apply_signal(
            Signal::Milestone {
                key: key.clone(),
                milestone: Milestone::Answered,
            },
            2,
        )?;
    }
    assert!(starts(runner).is_empty());
    Ok((parent, peer))
}

pub(super) fn transfer(
    runner: &mut Runner,
    source: &CallKey,
    number: &str,
) -> Result<(), ControlError> {
    let mut config = runner.config.clone();
    config.aors[0].contact = Some("sip:101@127.0.0.1:5061".into());
    let refer = super::transfer_tests::refer(&config, source, "101", number)?;
    runner.apply_signal(
        Signal::BlindTransferRequested {
            key: source.clone(),
            refer,
        },
        3,
    )
}

#[test]
fn a_busy_transfer_target_returns_both_phones_to_the_original_call() -> Result<(), ControlError> {
    let mut runner = office()?;
    let (source, peer) = answered_pair(&mut runner)?;
    transfer(&mut runner, &source, "103")?;
    let requests = starts(&mut runner);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].1, "103");
    assert_eq!(runner.control.call_slots().active, 3);
    runner.apply_signal(
        Signal::Terminated {
            key: requests[0].0.clone(),
            cause: 17,
        },
        4,
    )?;
    assert_transfer(
        &mut runner,
        &source,
        &peer,
        ReferProgress::Failed(ReferFailure::Busy),
    );
    assert_eq!(runner.control.call_slots().active, 2);
    runner.apply_signal(
        Signal::Terminated {
            key: peer,
            cause: 16,
        },
        5,
    )?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn forwarding_uses_the_starting_number_and_phone_profile_after_reload() -> Result<(), ControlError>
{
    let mut runner = office()?;
    let initial = runner.configuration_generation();
    runner.incoming_call(call("gateway", "5550101")?, 0)??;
    let invitations = starts(&mut runner);
    assert_eq!(invitations.len(), 2);
    let changed = OFFICE.replace("no_answer = \"103\"", "no_answer = \"102\"");
    let replacement = Config::from_toml(&changed).map_err(ControlError::Configuration)?;
    let settings = crate::control::CallSettings::configured(&replacement);
    let candidate = runner
        .control
        .prepare_configuration(replacement, settings)?;
    runner.config = runner.control.commit_configuration(candidate)?;
    assert_ne!(runner.configuration_generation(), initial);
    runner.settle(15_000)?;
    let mut requests = Vec::new();
    while let Some(effect) = runner.take_effect() {
        if let Effect::Start {
            settings, endpoint, ..
        } = effect
        {
            requests.push((settings, endpoint));
        }
    }
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].1, "103");
    assert_eq!(requests[0].0, initial);
    Ok(())
}

#[test]
fn an_answer_at_expiry_never_steals_the_forwarded_call() -> Result<(), ControlError> {
    let mut runner = office()?;
    runner.incoming_call(call("gateway", "5550101")?, 0)??;
    let invitations = starts(&mut runner);
    assert_eq!(invitations.len(), 2);
    runner.apply_signal(
        Signal::Milestone {
            key: invitations[1].0.clone(),
            milestone: Milestone::Answered,
        },
        15_000,
    )?;
    let forwarded = starts(&mut runner);
    assert_eq!(forwarded.len(), 1);
    assert_eq!(forwarded[0].1, "103");
    assert_eq!(runner.control.call_slots().active, 2);
    runner.settle(15_000)?;
    assert!(runner.take_effect().is_none());
    Ok(())
}

#[test]
fn the_group_deadline_cancels_every_unanswered_phone_and_forwards_once() -> Result<(), ControlError>
{
    let mut runner = office()?;
    runner.incoming_call(call("gateway", "5550101")?, 23)??;
    let invitations = starts(&mut runner);
    assert_eq!(invitations.len(), 2);
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(15_023));
    runner.settle(15_022)?;
    assert!(runner.take_effect().is_none());
    runner.settle(15_023)?;
    for (child, _) in &invitations {
        assert!(matches!(runner.take_effect(), Some(Effect::Release { key }) if key == *child));
    }
    let forwarded = starts(&mut runner);
    assert_eq!(forwarded.len(), 1);
    assert_eq!(forwarded[0].1, "103");
    assert_eq!(runner.wake()?, rusterisk_core::Wake::At(30_023));
    runner.settle(30_023)?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn forward_immediately_when_every_member_is_busy() -> Result<(), ControlError> {
    let mut runner = office()?;
    runner.incoming_call(call("gateway", "5550101")?, 0)??;
    let invitations = starts(&mut runner);
    assert_eq!(invitations.len(), 2);
    for (index, (key, _)) in invitations.into_iter().enumerate() {
        runner.apply_signal(Signal::Terminated { key, cause: 17 }, 1)?;
        if index == 0 {
            assert!(starts(&mut runner).is_empty());
            assert_eq!(runner.control.call_slots().active, 2);
        }
    }
    let forwarded = starts(&mut runner);
    assert_eq!(forwarded.len(), 1);
    assert_eq!(forwarded[0].1, "103");
    runner.apply_signal(
        Signal::Terminated {
            key: forwarded[0].0.clone(),
            cause: 17,
        },
        2,
    )?;
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}
