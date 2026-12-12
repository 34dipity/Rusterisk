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
