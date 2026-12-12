use rusterisk_api::ChannelId;
use rusterisk_config::Config;
use rusterisk_server::{ControlError, Controller, IncomingCall, Milestone, Signal};
use rusterisk_test_support::Wait;

// The control loop ends each request's turn, so the public interface can't fill one turn.
// The unit tests beside the control loop cover a full turn.
#[tokio::test]
async fn global_shutdown_cancels_effects_when_the_owned_signaling_scope_closes(
) -> Result<(), ControlError> {
    let config = Config::from_toml(
        r#"
[management]
username = "reader"
password = "password"
read_only = true
[extensions.101]
password = "first-password"
[extensions.200]
password = "second-password"
"#,
    )
    .map_err(ControlError::Configuration)?;
    let (controller, runner, effects) = Controller::new(config, 4);
    let task = tokio::spawn(runner.run());
    let key = controller
        .incoming(IncomingCall {
            id: ChannelId::try_from("incoming".to_owned())?,
            endpoint: "101".into(),
            caller: "101".into(),
            context: "101".into(),
            extension: "200".into(),
            target: rusterisk_server::IncomingTarget::Dialplan,
        })
        .await?;
    controller
        .signal(Signal::Milestone {
            key: key.clone(),
            milestone: Milestone::Answered,
        })
        .await?;
    Wait::Ready
        .bounded(async {
            let mut held = true;
            while effects.len() < effects.max_capacity() {
                let direction = if held {
                    rusterisk_core::PeerMediaDirection::SendOnly
                } else {
                    rusterisk_core::PeerMediaDirection::SendReceive
                };
                match controller
                    .signal(Signal::PeerDirection {
                        key: key.clone(),
                        direction,
                    })
                    .await
                {
                    Ok(()) => held = !held,
                    Err(ControlError::Capacity) => {}
                    Err(error) => return Err(error),
                }
                tokio::task::yield_now().await;
            }
            Ok::<_, ControlError>(())
        })
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))??;
    controller.shutdown();
    drop(effects);
    Wait::Ready
        .bounded(task)
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?
        .map_err(|error| ControlError::Adapter(error.to_string()))??;
    Ok(())
}
