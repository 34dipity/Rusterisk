use super::{
    answer_dialog_at, exchange, failure, final_response, finish_bye, invite_at,
    loopback_extensions::{bye_response, dialog_request},
    transfer_lifetime::{combine, finish},
    transfer_peer::{phones, Peer},
    transfer_signals::acknowledge,
    AudioPeer,
};
use rsipstack::sip::{headers::untyped::ToTypedHeader, HeadersExt, Method, SipMessage};
use rusterisk_config::Codec;
use rusterisk_media::{AudioFormat, RtpSender};
use rusterisk_server::{media::MediaHub, signaling::Signaling, ControlError, Controller};
use rusterisk_sip::Session;
use rusterisk_test_support::Wait;
use std::{
    collections::BTreeMap,
    convert::Infallible,
    net::{Ipv4Addr, SocketAddr},
};
use tokio::net::UdpSocket;

#[derive(Clone, Copy)]
enum Hangup {
    Caller,
    Called,
}

/// Stays on the path of each call and refuses a later server request that names no route.
struct Proxy {
    signal: UdpSocket,
    address: SocketAddr,
    server: SocketAddr,
    called: SocketAddr,
    senders: BTreeMap<String, (String, SocketAddr)>,
}

impl Proxy {
    fn route(&self) -> String {
        format!("<sip:{};lr;leg=home%2C1>", self.address)
    }

    fn request(
        &mut self,
        packet: &str,
        source: SocketAddr,
    ) -> Result<(String, SocketAddr), ControlError> {
        let SipMessage::Request(request) = SipMessage::try_from(packet).map_err(failure)? else {
            return Err(ControlError::Invalid("Expected a request"));
        };
        let via = request.top_via_header().map_err(failure)?;
        let typed = via.typed().map_err(failure)?;
        let branch = typed.branch().ok_or(ControlError::Invalid("No branch"))?;
        let branch = format!("{}-proxy", branch.value());
        self.senders
            .insert(branch.clone(), (via.value().to_owned(), source));
        let mut headers = format!(
            "Via: SIP/2.0/UDP {};branch={branch};rport\r\n",
            self.address
        );
        if request.method == Method::Invite {
            headers.push_str(&format!("Record-Route: {}\r\n", self.route()));
        }
        let packet = packet.replacen(&format!("Via: {}\r\n", via.value()), &headers, 1);
        let route = format!("\r\nRoute: {}", self.route());
        let onward = packet.replacen(&route, "", 1);
        if source != self.server {
            return Ok((onward, self.server));
        }
        if request.method == Method::Invite {
            return Ok((onward, self.called));
        }
        if onward == packet {
            return Err(failure(format!("{} names no route", request.method)));
        }
        let contact = request.uri.host_with_port.to_string();
        Ok((onward, contact.parse().map_err(failure)?))
    }

    fn response(&self, packet: &str) -> Result<(String, SocketAddr), ControlError> {
        let SipMessage::Response(response) = SipMessage::try_from(packet).map_err(failure)? else {
            return Err(ControlError::Invalid("Expected a response"));
        };
        let via = response.top_via_header().map_err(failure)?;
        let typed = via.typed().map_err(failure)?;
        let (sender, target) = typed
            .branch()
            .and_then(|branch| self.senders.get(branch.value()))
            .ok_or(ControlError::Invalid("Unknown proxy branch"))?;
        Ok((packet.replacen(via.value(), sender, 1), *target))
    }

    async fn run(mut self) -> Result<Infallible, ControlError> {
        let mut bytes = vec![0; 16385];
        loop {
            let (size, source) = self.signal.recv_from(&mut bytes).await.map_err(failure)?;
            let packet = std::str::from_utf8(&bytes[..size]).map_err(failure)?;
            let (packet, target) = if packet.starts_with("SIP/2.0 ") {
                self.response(packet)?
            } else {
                self.request(packet, source)?
            };
            self.signal
                .send_to(packet.as_bytes(), target)
                .await
                .map_err(failure)?;
        }
    }
}

async fn converse(
    [alice, bob]: [&Peer; 2],
    proxy: SocketAddr,
    hangup: Hangup,
) -> Result<(), ControlError> {
    invite_at(&alice.signal, proxy, alice.contact()?, alice.media()?).await?;
    let (bob_audio, bob_dialog, ack) =
        answer_dialog_at(&bob.signal, bob.contact()?, bob.media()?, Some("100")).await?;
    let answer = final_response(&alice.signal).await?;
    assert_eq!(answer.status_code.code(), 200);
    acknowledge(&bob.signal, &ack).await?;
    dialog_request(alice, &answer, Method::Ack, 2).await?;
    let description = std::str::from_utf8(&answer.body).map_err(failure)?;
    let alice_audio = Session::parse(description, &[Codec::Pcmu]).map_err(failure)?;
    let mut left = AudioPeer {
        socket: &alice.audio,
        target: alice_audio.remote,
        sender: RtpSender::new(AudioFormat::Pcmu, 0, [7; 10]).map_err(failure)?,
        sample: 4000,
    };
    let mut right = AudioPeer {
        socket: &bob.audio,
        target: bob_audio,
        sender: RtpSender::new(AudioFormat::Pcmu, 0, [8; 10]).map_err(failure)?,
        sample: -7000,
    };
    exchange(&mut left, &mut right, (-7000, 4000)).await?;
    match hangup {
        Hangup::Caller => {
            let branch = dialog_request(alice, &answer, Method::Bye, 3).await?;
            let call_id = answer.call_id_header().map_err(failure)?.value();
            tokio::try_join!(
                bye_response(&alice.signal, call_id, 3, &branch),
                finish_bye(&bob.signal)
            )?;
        }
        Hangup::Called => {
            let bye = bob_dialog
                .replacen("ACK ", "BYE ", 1)
                .replace("CSeq: 2 ACK", "CSeq: 2 BYE");
            bob.signal
                .send_to(bye.as_bytes(), proxy)
                .await
                .map_err(failure)?;
            let (reply, ()) =
                tokio::try_join!(final_response(&bob.signal), finish_bye(&alice.signal))?;
            assert_eq!(reply.status_code.code(), 200);
        }
    }
    Ok(())
}

async fn call_through_a_proxy(hangup: Hangup) -> Result<(), ControlError> {
    let local = Ipv4Addr::LOCALHOST.into();
    let alice = Peer::bind(local, local).await?;
    let bob = Peer::bind(local, local).await?;
    let charlie = Peer::bind(local, local).await?;
    let signal = UdpSocket::bind((local, 0)).await.map_err(failure)?;
    let address = signal.local_addr().map_err(failure)?;
    let mut config = phones(&bob, &charlie)?;
    let desk = config
        .aors
        .iter_mut()
        .find(|desk| desk.name == "100")
        .ok_or(ControlError::Invalid("Missing called phone"))?;
    desk.contact = Some(format!("sip:100@{address}"));
    let (controller, runner, _effects) = Controller::new(config.clone(), 4);
    let (media, hub, notices) = MediaHub::new(4);
    let signaling = Signaling::bind(config, controller.clone(), runner, media, notices).await?;
    let proxy = Proxy {
        signal,
        address,
        server: signaling.listeners()?[0].1,
        called: bob.contact()?,
        senders: BTreeMap::new(),
    };
    let hub = tokio::spawn(hub.run(controller.shutdown_signal()));
    let signaling = tokio::spawn(signaling.run(controller.shutdown_signal()));
    let call = async {
        converse([&alice, &bob], address, hangup).await?;
        Wait::Ready
            .bounded(controller.wait_until_idle())
            .await
            .map_err(|_| ControlError::Invalid("The hangup left a live call"))?
    };
    let result = tokio::select! {
        result = proxy.run() => result.map(|never| match never {}),
        result = call => result,
    };
    controller.shutdown();
    let (signaling, hub) = tokio::join!(finish(signaling), finish(hub));
    combine(combine(result, signaling), hub)
}

#[tokio::test]
async fn a_caller_hangs_up_a_call_that_a_proxy_relays() -> Result<(), ControlError> {
    call_through_a_proxy(Hangup::Caller).await
}

#[tokio::test]
async fn a_called_phone_hangs_up_a_call_that_a_proxy_relays() -> Result<(), ControlError> {
    call_through_a_proxy(Hangup::Called).await
}
