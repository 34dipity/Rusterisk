use super::{number_tests, Controller, Credentials, Runner};
use crate::{CallKey, ControlError, Effect, Milestone, Signal};
use rusterisk_api::calls::{CallId, CallRequest};
use rusterisk_config::Config;
use rusterisk_sip::{DialogRefer, Engine, Outbound, ReferFailure, ReferProgress, SipEvent};
use std::collections::BTreeSet;
use tokio::sync::mpsc;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

fn configuration() -> Result<Config, ControlError> {
    Config::from_toml(number_tests::OFFICE).map_err(failure)
}

fn desk() -> Result<Credentials, ControlError> {
    Credentials::new("reception".into(), "app-pass".into())
}

pub(super) fn refer(
    config: &Config,
    source: &CallKey,
    endpoint: &str,
    target: &str,
) -> Result<DialogRefer, ControlError> {
    use rsipstack::sip::{HeadersExt, SipMessage};
    let mut engine = Engine::new(config.clone(), [7; 32]);
    let started = engine
        .originate(
            Outbound {
                id: source.id.as_str().into(),
                generation: source.generation,
                endpoint: endpoint.into(),
                caller: "100".into(),
                local_rtp: "127.0.0.1:10000".parse().map_err(failure)?,
            },
            0,
        )
        .map_err(failure)?;
    let request = match SipMessage::try_from(
        started
            .datagrams
            .first()
            .ok_or(ControlError::Invalid("Missing outgoing INVITE"))?
            .bytes
            .as_slice(),
    )
    .map_err(failure)?
    {
        SipMessage::Request(request) => request,
        SipMessage::Response(_) => return Err(ControlError::Invalid("Expected outgoing INVITE")),
    };
    let via = request.via_header().map_err(failure)?.value();
    let from = request.from_header().map_err(failure)?.value();
    let to = format!(
        "{};tag=phone",
        request.to_header().map_err(failure)?.value()
    );
    let call_id = request.call_id_header().map_err(failure)?.value();
    let cseq = request.cseq_header().map_err(failure)?.value();
    let body = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=call\r\nc=IN IP4 127.0.0.1\r\nt=0 0\r\nm=audio 10002 RTP/AVP 0\r\na=sendrecv\r\n";
    let answered = format!(
        "SIP/2.0 200 OK\r\nVia: {via}\r\nFrom: {from}\r\nTo: {to}\r\nCall-ID: {call_id}\r\nCSeq: {cseq}\r\nContact: <sip:alice@127.0.0.1:5061>\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let peer = "127.0.0.1:5061".parse().map_err(failure)?;
    let answered = engine
        .receive(answered.as_bytes(), peer, 1)
        .map_err(failure)?;
    assert!(answered.events.iter().any(|event| matches!(event, SipEvent::Answered { id, generation, .. } if id == source.id.as_str() && *generation == source.generation)));
    let packet = format!(
        "REFER sip:100@127.0.0.1:5060 SIP/2.0\r\nVia: SIP/2.0/UDP 127.0.0.1:5061;branch=z9hG4bK-refer;rport\r\nFrom: {to}\r\nTo: {from}\r\nCall-ID: {call_id}\r\nCSeq: 100 REFER\r\nContact: <sip:alice@127.0.0.1:5061>\r\nRefer-To: <sip:{target}@outside.invalid>\r\nMax-Forwards: 70\r\nContent-Length: 0\r\n\r\n"
    );
    let requested = engine
        .receive(packet.as_bytes(), peer, 2)
        .map_err(failure)?;
    requested
        .events
        .into_iter()
        .find_map(|event| {
            if let SipEvent::BlindTransferRequested {
                id,
                generation,
                refer,
            } = event
            {
                (id == source.id.as_str() && generation == source.generation).then_some(refer)
            } else {
                None
            }
        })
        .ok_or(ControlError::Invalid("Missing outgoing transfer request"))
}

fn started(
    runner: &mut Runner,
    effects: &mut mpsc::Receiver<Effect>,
) -> Result<CallKey, ControlError> {
    let mut start = None;
    while let Some(effect) = runner.take_effect().or_else(|| effects.try_recv().ok()) {
        if let Effect::Start { key, .. } = effect {
            assert!(start.replace(key).is_none());
        }
    }
    start.ok_or(ControlError::Invalid("Expected one phone"))
}

fn prepare(
    runner: &mut Runner,
    effects: &mut mpsc::Receiver<Effect>,
    index: usize,
) -> Result<(CallId, [CallKey; 3]), ControlError> {
    let id = CallId::try_from(format!("transfer-{index}"))?;
    runner.app_call(
        &desk()?,
        id.clone(),
        super::CallCommand::Originate(CallRequest {
            from: "101".into(),
            number: "102".into(),
        }),
        0,
    )?;
    let source = started(runner, effects)?;
    runner.apply_signal(
        Signal::Milestone {
            key: source.clone(),
            milestone: Milestone::Answered,
        },
        1,
    )?;
    let survivor = started(runner, effects)?;
    runner.apply_signal(
        Signal::Milestone {
            key: survivor.clone(),
            milestone: Milestone::Answered,
        },
        2,
    )?;
    number_tests::transfer(runner, &source, "103")?;
    let target = started(runner, effects)?;
    Ok((id, [source, survivor, target]))
}

fn fill(runner: &mut Runner, key: &CallKey, count: usize) -> Result<(), ControlError> {
    for _ in 0..count {
        runner.emit_effect(Effect::Ring { key: key.clone() })?;
    }
    Ok(())
}

#[tokio::test]
async fn a_transfer_survivor_reserves_all_three_releases_and_the_result_before_hangup(
) -> Result<(), ControlError> {
    let (_controller, runner, mut effects) = Controller::new(configuration()?, 64);
    let mut runner = runner.compose();
    let (id, legs) = prepare(&mut runner, &mut effects, 0)?;
    fill(&mut runner, &legs[1], super::TURN_EFFECTS - 3)?;
    assert_eq!(runner.effect_room(), 3);
    assert!(matches!(
        runner.end_app_call(&desk()?, id.clone(), 4),
        Err(ControlError::Capacity)
    ));
    assert_eq!(runner.control.call_slots().active, 3);
    assert_eq!(runner.control.terminal_effect_reserve(), 7);
    assert!(matches!(runner.take_effect(), Some(Effect::Ring { .. })));
    runner.end_app_call(&desk()?, id, 4)?;
    let mut released = BTreeSet::new();
    let mut notified = 0;
    while let Some(effect) = runner.take_effect() {
        if let Effect::Release { key } = effect {
            assert!(released.insert(key));
        } else if let Effect::ReferProgress {
            progress: ReferProgress::Failed(ReferFailure::Cancelled),
            ..
        } = effect
        {
            notified += 1;
        } else {
            assert!(matches!(effect, Effect::Ring { .. }));
        }
    }
    assert_eq!(released, BTreeSet::from(legs));
    assert_eq!(notified, 1);
    assert_eq!(runner.control.terminal_effect_reserve(), 0);
    runner.close().await
}

#[tokio::test]
async fn shutdown_keeps_every_transfer_final_and_release_with_a_full_effect_channel(
) -> Result<(), ControlError> {
    let config = configuration()?;
    let (_controller, mut runner, mut effects) = Controller::new(config, 64);
    let mut participants = BTreeSet::new();
    for index in 0..21 {
        participants.extend(prepare(&mut runner, &mut effects, index)?.1);
    }
    assert_eq!(runner.control.terminal_effect_reserve(), 21 * 7);
    let survivor = participants
        .first()
        .ok_or(ControlError::Invalid("Missing transfer participant"))?
        .clone();
    fill(&mut runner, &survivor, 128)?;
    assert_eq!(effects.len(), 128);
    assert!(runner.pending_effects.is_empty());
    let (closed, drain) = {
        let mut close = std::pin::pin!(runner.close());
        assert!(futures_util::poll!(close.as_mut()).is_pending());
        let drain = tokio::spawn(async move {
            let mut received = Vec::new();
            while let Some(effect) = effects.recv().await {
                received.push(effect);
            }
            received
        });
        (close.await, drain)
    };
    drop(runner);
    let received = drain.await.map_err(failure)?;
    assert!(
        closed.is_ok(),
        "shutdown result={closed:?}; drained effects={}",
        received.len()
    );
    let mut released = BTreeSet::new();
    let mut finished = BTreeSet::new();
    let mut rings = 0;
    for effect in received {
        match effect {
            Effect::Release { key } => assert!(released.insert(key)),
            Effect::ReferProgress {
                token,
                progress: ReferProgress::Failed(ReferFailure::Cancelled),
                ..
            } => assert!(finished.insert(token)),
            Effect::Ring { key } => {
                assert_eq!(key, survivor);
                rings += 1;
            }
            Effect::Bridge { .. }
            | Effect::Gate { .. }
            | Effect::ReferProgress { .. }
            | Effect::RejectRefer { .. }
            | Effect::ControlRecording { .. }
            | Effect::ReserveWebSocket { .. }
            | Effect::EndRecording { .. }
            | Effect::PlayMedia { .. }
            | Effect::StartMusic { .. }
            | Effect::PrepareEarlyMusic { .. }
            | Effect::MusicClassUnavailable { .. }
            | Effect::ControlPlayback { .. }
            | Effect::Playback { .. }
            | Effect::Dtmf { .. }
            | Effect::PeerDirection { .. }
            | Effect::Answer { .. }
            | Effect::Start { .. }
            | Effect::ReleaseBridge { .. }
            | Effect::DialBridge { .. }
            | Effect::RecordMedia { .. }
            | Effect::ConnectExternalRtp { .. }
            | Effect::ConnectWebSocket { .. }
            | Effect::ConnectAudioSocket { .. } => {
                return Err(ControlError::Invalid("Unexpected transfer cleanup effect"));
            }
        }
    }
    assert_eq!(released, participants);
    assert_eq!((finished.len(), rings), (21, 128));
    Ok(())
}
