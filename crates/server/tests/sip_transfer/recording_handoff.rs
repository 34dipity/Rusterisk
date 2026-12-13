use super::{
    combine, exercise, failure, finish, ControlError, Exercise, Peer, RequestRoute, Survivor, Wait,
};
use super::{exchange, AudioPeer, Tracker};
use rusterisk_client::{CallEvent, CallEvents, CallId, Client, MediaRequest};
use rusterisk_config::Config;
use rusterisk_server::{runtime::Server, Controller};
use rusterisk_storage::WaveReader;
use std::{net::Ipv4Addr, path::Path};
use tokio::{net::UdpSocket, sync::mpsc};

pub(super) enum Observation<'a> {
    Snapshot,
    Record(&'a Client),
    Reload(&'a Client, &'a Config),
}

impl Observation<'_> {
    pub(super) fn recording(&self) -> Option<&Client> {
        match self {
            Self::Record(client) => Some(client),
            Self::Snapshot | Self::Reload(_, _) => None,
        }
    }

    pub(super) async fn before_consultation(
        &self,
        controller: &Controller,
    ) -> Result<(), ControlError> {
        if let Self::Reload(_, config) = self {
            controller.reload((*config).clone()).await?;
        }
        Ok(())
    }

    pub(super) async fn after_retry(&self, id: &CallId) -> Result<(), ControlError> {
        if let Self::Reload(client, _) = self {
            let result = client
                .call_media(
                    id,
                    &MediaRequest::Record {
                        name: "after-reload".to_owned().try_into()?,
                    },
                )
                .await;
            if !matches!(
                result,
                Err(rusterisk_client::Error::Api { status: 403, .. })
            ) {
                return Err(failure(format!(
                    "Expected the call's original media setting, got {result:?}"
                )));
            }
        }
        Ok(())
    }
}

pub(super) struct Capture<'a> {
    client: &'a Client,
    events: CallEvents,
    id: &'a CallId,
}

impl<'a> Capture<'a> {
    pub(super) async fn start(
        client: &'a Client,
        id: &'a CallId,
        caller: &mut AudioPeer<'_>,
        peer: &mut AudioPeer<'_>,
    ) -> Result<Self, ControlError> {
        let mut events = client.events().await.map_err(failure)?;
        assert!(matches!(
            Wait::Ready.bounded(events.next()).await.map_err(failure)?.map_err(failure)?,
            Some(CallEvent::Snapshot { calls }) if matches!(calls.as_slice(), [call] if call.id == *id)
        ));
        client
            .call_media(
                id,
                &MediaRequest::Record {
                    name: "original".to_owned().try_into()?,
                },
            )
            .await
            .map_err(failure)?;
        caller.sample = 5000;
        peer.sample = 7000;
        exchange(caller, peer, (7000, 5000)).await?;
        peer.sample = -7000;
        Ok(Self { client, events, id })
    }

    async fn stored(&mut self, expected: &str) -> Result<(), ControlError> {
        Wait::Ready
            .bounded(async {
                for _ in 0..8 {
                    match self.events.next().await.map_err(failure)? {
                        Some(CallEvent::Updated { call }) if call.id == *self.id => {}
                        Some(CallEvent::RecordingFinished { id, name, stored }) => {
                            assert_eq!(id, *self.id);
                            assert_eq!(name.as_str(), expected);
                            assert!(stored, "storage failed for {expected}");
                            return Ok(());
                        }
                        event => {
                            return Err(failure(format!("Unexpected recording event {event:?}")))
                        }
                    }
                }
                Err(ControlError::Invalid("Missing recording result"))
            })
            .await
            .map_err(|_| failure(format!("Missing recording result for {expected}")))?
    }

    pub(super) async fn finish(
        mut self,
        peer: &mut AudioPeer<'_>,
        target: &mut AudioPeer<'_>,
    ) -> Result<(), ControlError> {
        self.stored("original").await?;
        let name = rusterisk_api::ChannelId::try_from("replacement".to_owned())?;
        self.client
            .call_media(self.id, &MediaRequest::Record { name: name.clone() })
            .await
            .map_err(failure)?;
        peer.sample = -7000;
        target.sample = -5000;
        exchange(peer, target, (-5000, -7000)).await?;
        self.client
            .call_media(self.id, &MediaRequest::StopRecording { name })
            .await
            .map_err(failure)?;
        self.stored("replacement").await
    }
}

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
    run(Trial::TwoRecordings).await
}

#[tokio::test]
async fn a_second_transfer_preserves_the_media_setting_from_before_reload(
) -> Result<(), ControlError> {
    run(Trial::EnableDuringCall).await
}

#[derive(Clone, Copy)]
enum Trial {
    TwoRecordings,
    EnableDuringCall,
}

async fn run(trial: Trial) -> Result<(), ControlError> {
    let ip = Ipv4Addr::LOCALHOST.into();
    let first = Peer::bind(ip, ip).await?;
    let bob = Peer::bind(ip, ip).await?;
    let second = Peer::bind(ip, ip).await?;
    let charlie = Peer::bind(ip, ip).await?;
    let settings = |media: bool| -> Result<Config, ControlError> {
        let mut config = super::super::transfer_peer::with_routes(
            &bob,
            &charlie,
            &format!(
                r#"
[applications.desk]
password = "app-pass"
destinations = ["100"]
media = {media}
[[routes]]
from = ["101"]
number = "700"
application = "desk"
destination = "100"
"#
            ),
        )?;
        config.http.bind.set_port(0);
        if matches!(trial, Trial::EnableDuringCall) {
            let desk = config
                .aors
                .iter_mut()
                .find(|aor| aor.name == "phone")
                .ok_or(ControlError::Invalid("Missing transfer destination"))?;
            desk.contact = Some(format!("sip:phone@{}", first.contact()?));
        }
        Ok(config)
    };
    let (config, replacement, operation, port_count) = match trial {
        Trial::TwoRecordings => (settings(true)?, None, Exercise::PeerEnded(Survivor::Bob), 4),
        Trial::EnableDuringCall => (
            settings(false)?,
            Some(settings(true)?),
            Exercise::RetryAfterBusy("101"),
            5,
        ),
    };
    let root = tempfile::tempdir().map_err(failure)?;
    let server = Server::bind(config, 8, root.path().to_owned()).await?;
    let address = server
        .sip_listeners()?
        .into_iter()
        .find(|(name, _)| name == "udp")
        .ok_or(ControlError::Invalid("Missing SIP listener"))?
        .1;
    let client = Client::new(
        &format!("http://{}", server.local_addr()?),
        "desk",
        "app-pass",
    )
    .map_err(failure)?;
    let controller = server.controller();
    let running = tokio::spawn(server.run());
    let (ports, mut released) = mpsc::channel(port_count);
    let observer = controller.clone();
    let worker = tokio::spawn(async move {
        let media = match &replacement {
            Some(settings) => Observation::Reload(&client, settings),
            None => Observation::Record(&client),
        };
        exercise(
            [first, bob, second, charlie],
            [address; 2],
            ports,
            operation,
            [RequestRoute::Direct(address), RequestRoute::Direct(address)],
            Some(Tracker {
                controller: observer,
                media,
            }),
        )
        .await
    });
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
    for _ in 0..port_count {
        let media = released.try_recv().map_err(failure)?;
        let _bound = UdpSocket::bind(media).await.map_err(failure)?;
    }
    match trial {
        Trial::TwoRecordings => {
            recorded_signal(root.path(), "original", 12000)?;
            recorded_signal(root.path(), "replacement", -12000)?;
        }
        Trial::EnableDuringCall => {
            assert!(!root
                .path()
                .join("recordings/after-reload.wav")
                .try_exists()
                .map_err(failure)?);
        }
    }
    root.close().map_err(failure)
}
