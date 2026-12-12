use super::{io, request, Config, Controller, Router, StatusCode, Wait, DIAL, SETTINGS};
use rusterisk_server::{CallKey, Effect, Milestone, Signal};
use tokio::sync::mpsc;

const LOGIN: &str = "desk:desk-pass";

struct Connected {
    app: Router,
    control: Controller,
    effects: mpsc::Receiver<Effect>,
    root: CallKey,
    peer: CallKey,
    bridge: u64,
}

async fn next(effects: &mut mpsc::Receiver<Effect>) -> io::Result<Effect> {
    Wait::Ready
        .bounded(effects.recv())
        .await
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("Missing media effect"))
}

async fn answer(control: &Controller, effects: &mut mpsc::Receiver<Effect>) -> io::Result<CallKey> {
    let Effect::Start { key, .. } = next(effects).await? else {
        return Err(io::Error::other("Missing call"));
    };
    for signal in [
        Signal::DtmfReady {
            key: key.clone(),
            events: u16::MAX,
        },
        Signal::Milestone {
            key: key.clone(),
            milestone: Milestone::Answered,
        },
    ] {
        control.signal(signal).await.map_err(io::Error::other)?;
    }
    Ok(key)
}

async fn exercise<F, Fut>(check: F) -> io::Result<()>
where
    F: FnOnce(Connected) -> Fut,
    Fut: std::future::Future<Output = io::Result<()>>,
{
    let text = SETTINGS.replace("[applications.desk]", "[applications.desk]\nmedia = true");
    let config = Config::from_toml(&text).map_err(io::Error::other)?;
    let (control, runner, mut effects) = Controller::new(config, 8);
    let app = super::router(control.clone());
    let running = tokio::spawn(runner.run());
    let test = async {
        let result = request(&app, "PUT", "/calls/order-1", LOGIN, DIAL).await?;
        assert_eq!(result.status(), StatusCode::OK);
        let root = answer(&control, &mut effects).await?;
        let peer = answer(&control, &mut effects).await?;
        let Effect::DialBridge {
            generation: bridge, ..
        } = next(&mut effects).await?
        else {
            return Err(io::Error::other("Missing bridge"));
        };
        check(Connected {
            app,
            control: control.clone(),
            effects,
            root,
            peer,
            bridge,
        })
        .await
    };
    let result = Wait::Scenario.bounded(test).await;
    control.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    result.map_err(io::Error::other)?
}

async fn media(app: &Router, text: &str) -> io::Result<StatusCode> {
    Ok(request(app, "POST", "/calls/order-1/media", LOGIN, text)
        .await?
        .status())
}

#[tokio::test]
async fn send_digits_uses_only_the_selected_phone_and_negotiated_events() -> io::Result<()> {
    exercise(|mut session| async move {
        assert_eq!(
            media(
                &session.app,
                r#"{"operation":"send_digits","side":"source","digits":"?!"}"#
            )
            .await?,
            StatusCode::BAD_REQUEST
        );
        for (side, target) in [("source", &session.root), ("destination", &session.peer)] {
            let text = format!(r#"{{"operation":"send_digits","side":"{side}","digits":"7#"}}"#);
            assert_eq!(media(&session.app, &text).await?, StatusCode::ACCEPTED);
            let Effect::Dtmf { key, mut command } = next(&mut session.effects).await? else {
                return Err(io::Error::other("Missing digits"));
            };
            assert_eq!(&key, target);
            for (now, digit) in [(0, '7'), (1000, '#')] {
                let tone = command
                    .sequence
                    .advance(now)
                    .map_err(|_| io::Error::other("Digit sequence failed"))?;
                assert_eq!(tone.map(|t| t.digit.symbol()), Some(digit));
            }
            session
                .control
                .signal(Signal::DtmfFinished {
                    key,
                    token: command.token,
                })
                .await
                .map_err(io::Error::other)?;
        }
        assert_ne!(session.bridge, 0);
        assert!(session.effects.try_recv().is_err());
        Ok(())
    })
    .await
}

#[tokio::test]
async fn queued_sounds_follow_request_order_after_failed_and_duplicate_completions(
) -> io::Result<()> {
    use rusterisk_server::{MediaOwner, PlaybackCompletion};
    exercise(|mut session| async move {
        for name in ["welcome", "details", "closing"] {
            let body = format!(r#"{{"operation":"play","side":"source","sound":"{name}"}}"#);
            assert_eq!(media(&session.app, &body).await?, StatusCode::ACCEPTED);
        }
        let owner = MediaOwner::Channel(session.root);
        let mut previous = None;
        for name in ["welcome", "details", "closing"] {
            let Effect::PlayMedia {
                owner: target,
                token,
                media,
                ..
            } = next(&mut session.effects).await?
            else {
                return Err(io::Error::other("Missing playback"));
            };
            assert_eq!(target, owner);
            assert!(matches!(media, rusterisk_api::MediaUri::Sound(id) if id.as_str() == name));
            assert!(session.effects.try_recv().is_err());
            if let Some(stale) = previous {
                session
                    .control
                    .signal(Signal::MediaPlaybackFinished {
                        owner: owner.clone(),
                        token: stale,
                        completion: PlaybackCompletion::Completed,
                    })
                    .await
                    .map_err(io::Error::other)?;
            }
            session
                .control
                .signal(Signal::MediaPlaybackFinished {
                    owner: owner.clone(),
                    token,
                    completion: PlaybackCompletion::Failed,
                })
                .await
                .map_err(io::Error::other)?;
            previous = Some(token);
        }
        Ok(())
    })
    .await
}

#[tokio::test]
async fn abandoning_a_pending_recording_cancels_only_its_audio_task() -> io::Result<()> {
    exercise(|mut session|async move{
        let (owner,token)={
            let pending=media(&session.app,r#"{"operation":"record","name":"abandoned"}"#);
            tokio::pin!(pending);
            let effect=tokio::select!{
                result=&mut pending=>return Err(io::Error::other(format!("Unexpected early reply {result:?}"))),
                effect=next(&mut session.effects)=>effect?,
            };
            let Effect::RecordMedia{owner,token,..}=effect else{return Err(io::Error::other("Missing recording"));};
            let live=super::get(&session.app,"/calls/order-1",Some(LOGIN)).await?;
            assert_eq!(live.status(),StatusCode::OK);
            (owner,token)
        };
        assert!(matches!(next(&mut session.effects).await?, Effect::EndRecording{owner:current,token:task,mode:rusterisk_server::media::RecordingEnd::Cancel} if current==owner&&task==token));
        session.control.signal(Signal::RecordingFinished{owner,token,result:Ok(())}).await.map_err(io::Error::other)?;
        let result=super::get(&session.app,"/calls/order-1",Some(LOGIN)).await?;
        assert_eq!(super::snapshot(result).await?.state,rusterisk_api::calls::CallState::Answered);
        Ok(())
    }).await
}

#[tokio::test]
async fn a_storage_refusal_never_reports_recording_success() -> io::Result<()> {
    exercise(|mut session| async move {
        let start = media(&session.app, r#"{"operation":"record","name":"existing"}"#);
        tokio::pin!(start);
        let effect = tokio::select! {
            reply = &mut start => return Err(io::Error::other(format!("Premature recording reply: {reply:?}"))),
            effect = next(&mut session.effects) => effect?,
        };
        let Effect::RecordMedia { owner, token, .. } = effect else {
            return Err(io::Error::other("Missing recording"));
        };
        session.control.signal(Signal::RecordingAdmitted { owner, token, result:Err(rusterisk_server::ControlError::Conflict("Recording already exists")) }).await.map_err(io::Error::other)?;
        assert_eq!(start.await?, StatusCode::CONFLICT);
        assert!(session.effects.try_recv().is_err());
        Ok(())
    }).await
}

#[tokio::test]
async fn recording_waits_for_storage_and_captures_the_answered_pair() -> io::Result<()> {
    exercise(|mut session| async move {
        let start = r#"{"operation":"record","name":"visit"}"#;
        let storage = async {
            let Effect::RecordMedia { owner, token, name, .. } = next(&mut session.effects).await? else {
                return Err(io::Error::other("Missing recording"));
            };
            assert!(matches!(&owner, rusterisk_server::MediaOwner::Bridge { generation, .. } if *generation == session.bridge));
            assert_eq!(name.as_str(), "visit");
            session.control.signal(Signal::RecordingAdmitted { owner:owner.clone(), token, result:Ok(()) }).await.map_err(io::Error::other)?;
            Ok((owner, token))
        };
        let (status, (owner, token)) = tokio::try_join!(async {
            let status = media(&session.app, start).await?;
            if status != StatusCode::ACCEPTED {
                return Err(io::Error::other(format!("Recording refused with {status}")));
            }
            Ok(status)
        }, storage)?;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(media(&session.app, start).await?, StatusCode::CONFLICT);
        assert_eq!(media(&session.app, r#"{"operation":"stop_recording","name":"other"}"#).await?, StatusCode::NOT_FOUND);
        let result = media(&session.app, r#"{"operation":"stop_recording","name":"visit"}"#).await?;
        assert_eq!(result, StatusCode::ACCEPTED);
        assert!(matches!(next(&mut session.effects).await?, Effect::EndRecording{owner: end, token: ended, ..} if end == owner && token == ended));
        session.control.signal(Signal::RecordingFinished {owner,token,result:Ok(())}).await.map_err(io::Error::other)?;
        Ok(())
    }).await
}

#[tokio::test]
async fn a_local_sound_targets_one_live_participant() -> io::Result<()> {
    use rusterisk_server::MediaOwner;
    exercise(|mut session| async move {
        let result = media(
            &session.app,
            r#"{"operation":"play","side":"destination","sound":"en/hello"}"#,
        )
        .await?;
        assert_eq!(result, StatusCode::ACCEPTED);
        let Effect::PlayMedia {
            owner,
            media: sound,
            ..
        } = next(&mut session.effects).await?
        else {
            return Err(io::Error::other("Missing sound"));
        };
        assert_eq!(owner, MediaOwner::Channel(session.peer));
        assert!(matches!(sound, rusterisk_api::MediaUri::Sound(id) if id.as_str()=="en/hello"));
        assert!(session.effects.try_recv().is_err());
        Ok(())
    })
    .await
}
