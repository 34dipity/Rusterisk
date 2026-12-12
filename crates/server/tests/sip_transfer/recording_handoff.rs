use super::{
    combine, exercise, failure, finish, ControlError, Exercise, Peer, RequestRoute, Survivor, Wait,
};
use rusterisk_server::runtime::Server;
use rusterisk_storage::WaveReader;
use std::{net::Ipv4Addr, path::Path};
use tokio::{net::UdpSocket, sync::mpsc};

fn recorded_signal(root: &Path, name: &str, expected: i32) -> Result<(), ControlError> {
    let path = root.join(format!("recordings/{name}.wav"));
    let mut file = WaveReader::open(&path).map_err(failure)?;
    let mut matches = 0;
    for _ in 0..500 {
        let Some(frame) = file.read_frame().map_err(failure)? else {
            assert!(
                matches >= 3,
                "{name} had {matches} frames of the expected mix"
            );
            return Ok(());
        };
        for sample in frame.samples() {
            assert!(
                (i32::from(*sample) + expected).abs() > 500,
                "{name} contained the other bridge"
            );
        }
        if frame
            .samples()
            .iter()
            .all(|sample| (i32::from(*sample) - expected).abs() < 500)
        {
            matches += 1;
        }
    }
    Err(ControlError::Invalid(
        "Recording exceeded the call duration",
    ))
}

#[tokio::test]
async fn the_same_call_id_reports_separate_recordings_before_and_after_consultation(
) -> Result<(), ControlError> {
    let ip = Ipv4Addr::LOCALHOST.into();
    let first = Peer::bind(ip, ip).await?;
    let bob = Peer::bind(ip, ip).await?;
    let second = Peer::bind(ip, ip).await?;
    let charlie = Peer::bind(ip, ip).await?;
    let mut config = super::super::transfer_peer::with_routes(
        &bob,
        &charlie,
        r#"
[applications.desk]
password = "app-pass"
destinations = ["100"]
media = true
[[routes]]
from = ["101"]
number = "700"
application = "desk"
destination = "100"
"#,
    )?;
    config.http.bind.set_port(0);
    let root = tempfile::tempdir().map_err(failure)?;
    let server = Server::bind(config, 8, root.path().to_owned()).await?;
    let address = server
        .sip_listeners()?
        .into_iter()
        .find(|(name, _)| name == "udp")
        .ok_or(ControlError::Invalid("Missing SIP listener"))?
        .1;
    let controller = server.controller();
    let running = tokio::spawn(server.run());
    let (ports, mut released) = mpsc::channel(4);
    let worker = tokio::spawn(exercise(
        [first, bob, second, charlie],
        [address; 2],
        ports,
        Exercise::PeerEnded(Survivor::Bob),
        [RequestRoute::Direct(address), RequestRoute::Direct(address)],
        Some(controller.clone()),
    ));
    let result = async {
        finish(worker).await?;
        Wait::Ready
            .bounded(controller.wait_until_idle())
            .await
            .map_err(failure)?
    }
    .await;
    controller.shutdown();
    combine(result, finish(running).await)?;
    for _ in 0..4 {
        let media = released.try_recv().map_err(failure)?;
        let _bound = UdpSocket::bind(media).await.map_err(failure)?;
    }
    recorded_signal(root.path(), "original", 12000)?;
    recorded_signal(root.path(), "replacement", -12000)?;
    root.close().map_err(failure)
}
