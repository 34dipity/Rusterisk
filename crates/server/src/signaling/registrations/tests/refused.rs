use super::{config, State};
use crate::{media::MediaHub, signaling::Signaling, ControlError, Controller};
use std::time::Duration;
use tokio::sync::watch;

#[tokio::test(start_paused = true)]
async fn a_refused_datagram_leaves_the_registration_retrying() -> Result<(), ControlError> {
    // A socket needs a separate permission to send to the broadcast address.
    let config = config(&["255.255.255.255:5060"], 0)?;
    let (controller, runner, _effects) = Controller::new(config.clone(), 16);
    let (media, _hub, notices) = MediaHub::new(16);
    let mut signaling = Signaling::bind(config, controller.clone(), runner, media, notices).await?;
    let (_stopper, mut stop) = watch::channel(false);
    tokio::select! {
        stopped = signaling.serve(&mut stop, controller.clock()) => stopped?,
        () = tokio::time::sleep(Duration::from_secs(3)) => {}
    }
    assert!(matches!(
        signaling.registrations.clients[0].state,
        State::Trying { .. }
    ));
    Ok(())
}
