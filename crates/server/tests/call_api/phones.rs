use rusterisk_client::{
    CallEvent, CallEvents, CallId, CallRequest, CallState, ChooseDestination, Client,
};
use rusterisk_config::{Codec, Config, Dtmf};
use rusterisk_server::{runtime::Server, ControlError, Controller};
use std::net::{Ipv4Addr, SocketAddr};
use tokio::{net::UdpSocket, task::JoinHandle};

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

pub struct Phones {
    pub client: Client,
    pub target: SocketAddr,
    controller: Controller,
    serving: JoinHandle<Result<(), ControlError>>,
    data: tempfile::TempDir,
}

impl Phones {
    pub async fn start(
        peers: &[UdpSocket; 2],
        bind: Ipv4Addr,
        webrtc: bool,
        dtmf: Dtmf,
        codecs: &[Codec],
    ) -> Result<Self, ControlError> {
        let mut config = Config::from_toml(&format!(
            r#"
sip = "{bind}:0"
http = "127.0.0.1:0"
[extensions.101]
username = "phone"
password = "test-password"
[extensions.102]
password = "other-password"
[applications.calls]
password = "call-password"
originate_from = ["101"]
destinations = ["102"]
media = true
[[routes]]
from = ["101"]
number = "100"
destination = "102"
application = "calls"
"#
        ))
        .map_err(failure)?;
        for (address, peer) in config.aors.iter_mut().zip(peers) {
            address.contact = Some(format!("sip:phone@{}", peer.local_addr().map_err(failure)?));
        }
        for endpoint in &mut config.endpoints {
            endpoint.webrtc = webrtc;
            endpoint.dtmf = dtmf;
            endpoint.codecs = codecs.to_vec();
        }
        config.rtp.start = 0;
        config.rtp.end = 0;
        let data = tempfile::tempdir().map_err(failure)?;
        let server = Server::bind(config, 8, data.path().to_owned()).await?;
        let client = Client::new(
            &format!("http://{}", server.local_addr()?),
            "calls",
            "call-password",
        )
        .map_err(failure)?;
        let mut target = server
            .sip_listeners()?
            .first()
            .ok_or(ControlError::Invalid("Missing listener"))?
            .1;
        target.set_ip(Ipv4Addr::LOCALHOST.into());
        let controller = server.controller();
        let serving = tokio::spawn(server.run());
        Ok(Self {
            client,
            target,
            controller,
            serving,
            data,
        })
    }

    pub async fn dial(&self) -> Result<CallId, ControlError> {
        let id = CallId::try_from("pair".to_owned())?;
        let accepted = self
            .client
            .originate(
                &id,
                &CallRequest {
                    from: "101".into(),
                    number: "102".into(),
                },
            )
            .await
            .map_err(failure)?;
        assert_eq!(accepted.state, CallState::Calling);
        Ok(id)
    }

    pub async fn choose(&self, events: &mut CallEvents) -> Result<CallId, ControlError> {
        let Some(CallEvent::Incoming { call }) = events.next().await.map_err(failure)? else {
            return Err(ControlError::Invalid("Missing incoming call"));
        };
        assert_eq!(call.state, CallState::AwaitingDestination);
        let ringing = self
            .client
            .choose_destination(
                &call.id,
                &ChooseDestination {
                    destination: "102".into(),
                },
            )
            .await
            .map_err(failure)?;
        assert_eq!(ringing.state, CallState::Ringing);
        Ok(call.id)
    }

    pub async fn stop(self) -> Result<(), ControlError> {
        self.shutdown().await?.close().map_err(failure)
    }

    pub async fn shutdown(self) -> Result<tempfile::TempDir, ControlError> {
        self.controller.shutdown();
        self.serving.await.map_err(failure)??;
        Ok(self.data)
    }
}
