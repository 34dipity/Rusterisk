use super::{
    answer, failure, late_answer, registration::register, transfer_peer::Peer, wire::finish_bye,
};
use rsipstack::sip::{HeadersExt, Method};
use rusterisk_client::{CallId, CallRequest, CallState, Client};
use rusterisk_config::{Codec, Config};
use rusterisk_server::{runtime::Server, ControlError};
use rusterisk_sip::{ReachableAddress, Session};
use rusterisk_test_support::Wait;
use serde_json::Value;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    ReadOnly,
    Echo,
    Busy,
    Unanswered,
    Silent,
    Wrong,
    Interrupt,
}

async fn audio(peer: &Peer, scenario: Scenario) -> Result<(), ControlError> {
    if matches!(scenario, Scenario::Busy | Scenario::Unanswered) {
        let (invite, target) = late_answer::receive(&peer.signal, Method::Invite).await?;
        let to = format!("{};tag=probe", invite.to_header().map_err(failure)?.value());
        let status = if scenario == Scenario::Busy {
            "486 Busy Here"
        } else {
            "180 Ringing"
        };
        peer.signal
            .send_to(
                late_answer::reply(&invite, status, &to, "", "")?.as_bytes(),
                target,
            )
            .await
            .map_err(failure)?;
        return Ok(());
    }
    let target = answer(&peer.signal, &peer.audio).await?;
    let mut data = [0; 2048];
    loop {
        let (len, source) = peer
            .audio
            .data()
            .recv_from(&mut data)
            .await
            .map_err(failure)?;
        assert_eq!(source, target);
        if len < 12 {
            return Err(ControlError::Invalid("Incomplete test packet"));
        }
        let packet = &mut data[..len];
        match scenario {
            Scenario::Echo => {}
            Scenario::Wrong => packet[12..].fill(0x90),
            Scenario::Silent => packet[12..].fill(0xff),
            Scenario::Busy | Scenario::Unanswered | Scenario::Interrupt | Scenario::ReadOnly => {
                return Err(ControlError::Invalid("Unexpected media scenario"))
            }
        }
        peer.audio
            .data()
            .send_to(packet, target)
            .await
            .map_err(failure)?;
    }
}

async fn interrupt(client: &reqwest::Client, url: &str, peer: &Peer) -> Result<(), ControlError> {
    let response = client
        .post(url)
        .basic_auth("app", Some("test-password"))
        .send();
    let (reply, received) =
        tokio::join!(response, late_answer::receive(&peer.signal, Method::Invite));
    let reply = reply.map_err(failure)?;
    assert_eq!(reply.status(), 200);
    let (invite, target) = received?;
    let to = format!(
        "{};tag=late-probe",
        invite.to_header().map_err(failure)?.value()
    );
    peer.signal
        .send_to(
            late_answer::reply(&invite, "180 Ringing", &to, "", "")?.as_bytes(),
            target,
        )
        .await
        .map_err(failure)?;
    drop(reply);
    let (cancel, _) = late_answer::receive(&peer.signal, Method::Cancel).await?;
    late_answer::cancellation(&invite, &cancel)?;
    peer.signal
        .send_to(
            late_answer::reply(&cancel, "200 OK", &to, "", "")?.as_bytes(),
            target,
        )
        .await
        .map_err(failure)?;
    let session = Session::parse(
        std::str::from_utf8(&invite.body).map_err(failure)?,
        &[Codec::Pcmu],
    )
    .map_err(failure)?;
    let local = ReachableAddress::new(peer.media()?).map_err(failure)?;
    let sdp = session.answer(local, 1).map_err(failure)?;
    let headers = format!(
        "Contact: <sip:echo@{}>\r\nContent-Type: application/sdp\r\n",
        peer.contact()?
    );
    peer.signal
        .send_to(
            late_answer::reply(&invite, "200 OK", &to, &headers, &sdp)?.as_bytes(),
            target,
        )
        .await
        .map_err(failure)?;
    let (ack, _) = late_answer::receive(&peer.signal, Method::Ack).await?;
    let (bye, _) = late_answer::receive(&peer.signal, Method::Bye).await?;
    late_answer::teardown(&ack, &bye)?;
    peer.signal
        .send_to(
            late_answer::reply(&bye, "200 OK", &to, "", "")?.as_bytes(),
            target,
        )
        .await
        .map_err(failure)?;
    Ok(())
}

async fn probe(scenario: Scenario) -> Result<(), ControlError> {
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let peer = Peer::bind(ip, ip).await?;
    let keep = Peer::bind(ip, ip).await?;
    let other = Peer::bind(ip, ip).await?;
    let config = Config::from_toml(&format!(
        r#"
sip = "127.0.0.1:0"
http = "127.0.0.1:0"
[management]
username = "app"
password = "test-password"
read_only = {}
[extensions.101]
password = "echo-password"
[extensions.102]
password = "keep-password"
[extensions.103]
password = "other-password"
[trunks.gateway]
username = "line"
password = "line-password"
contact = "sip:line@127.0.0.1:5070"
[applications.keep]
password = "keep-app-password"
originate_from = ["102"]
destinations = ["103"]
"#,
        scenario == Scenario::ReadOnly
    ))
    .map_err(failure)?;
    let root = tempfile::tempdir().map_err(failure)?;
    let server = Server::bind(config, 8, root.path().into()).await?;
    let address: SocketAddr = server.local_addr()?;
    let sip = server.sip_listeners()?[0].1;
    let controller = server.controller();
    let run = tokio::spawn(server.run());
    let result = Wait::Scenario
        .bounded(async {
            let client = reqwest::Client::builder()
                .no_proxy()
                .timeout(Wait::Scenario.duration())
                .build()
                .map_err(failure)?;
            let limit = if scenario == Scenario::Interrupt {
                6
            } else {
                2
            };
            let url = format!("http://{address}/rusterisk/test-calls/101?deadline_seconds={limit}");
            let test = |url: &str| client.post(url).basic_auth("app", Some("test-password"));
            if scenario == Scenario::ReadOnly {
                assert_eq!(test(&url).send().await.map_err(failure)?.status(), 403);
                return Ok(());
            }
            assert_eq!(
                test(&url.replace("/101?", "/gateway?"))
                    .send()
                    .await
                    .map_err(failure)?
                    .status(),
                404
            );
            for (phone, number, password) in [
                (&peer, "101", "echo-password"),
                (&keep, "102", "keep-password"),
                (&other, "103", "other-password"),
            ] {
                register(
                    &phone.signal,
                    sip,
                    phone.contact()?,
                    number,
                    password,
                    1,
                    120,
                )
                .await?;
            }
            let app = Client::new(&format!("http://{address}"), "keep", "keep-app-password")
                .map_err(failure)?;
            let id = CallId::try_from("keep-call".to_owned())?;
            app.originate(
                &id,
                &CallRequest {
                    from: "102".into(),
                    number: "103".into(),
                },
            )
            .await
            .map_err(failure)?;
            use rusterisk_media::{AudioFormat, RtpSender};
            let mut left = super::AudioPeer {
                socket: &keep.audio,
                target: answer(&keep.signal, &keep.audio).await?,
                sender: RtpSender::new(AudioFormat::Pcmu, 0, [7; 10]).map_err(failure)?,
                sample: 4000,
            };
            let mut right = super::AudioPeer {
                socket: &other.audio,
                target: answer(&other.signal, &other.audio).await?,
                sender: RtpSender::new(AudioFormat::Pcmu, 0, [8; 10]).map_err(failure)?,
                sample: -7000,
            };
            super::exchange(&mut left, &mut right, (-7000, 4000)).await?;
            if scenario == Scenario::Interrupt {
                interrupt(&client, &url, &peer).await?;
            } else {
                let request = async {
                    let reply = client
                        .post(&url)
                        .basic_auth("app", Some("test-password"))
                        .send()
                        .await
                        .map_err(failure)?;
                    assert_eq!(reply.status(), 200);
                    Ok::<Value, ControlError>(serde_json::from_slice(
                        &reply.bytes().await.map_err(failure)?,
                    )?)
                };
                tokio::pin!(request);
                let result = tokio::select! {
                    out = &mut request => out?,
                    done = audio(&peer,scenario) => {
                        done?;
                        request.await?
                    }
                };
                let (outcome, answered) = match scenario {
                    Scenario::Echo => ("verified", true),
                    Scenario::Busy => ("busy", false),
                    Scenario::Unanswered => ("no_answer", false),
                    Scenario::Wrong => ("signal_mismatch", true),
                    Scenario::Silent => ("silent", true),
                    Scenario::Interrupt | Scenario::ReadOnly => {
                        return Err(ControlError::Invalid("Unexpected completion"))
                    }
                };
                assert_eq!(result["outcome"], outcome);
                assert_eq!(result["accepted"], true);
                assert_eq!(result["answered"], answered);
                assert_eq!(result["signal_verified"], scenario == Scenario::Echo);
            }
            left.sample = -3000;
            right.sample = 8000;
            super::exchange(&mut left, &mut right, (8000, -3000)).await?;
            assert_eq!(
                app.call(&id).await.map_err(failure)?.state,
                CallState::Connected
            );
            app.end_call(&id).await.map_err(failure)?;
            finish_bye(&keep.signal).await?;
            finish_bye(&other.signal).await?;
            Wait::Ready
                .bounded(controller.wait_until_idle())
                .await
                .map_err(failure)??;
            Ok(())
        })
        .await
        .map_err(failure)
        .and_then(std::convert::identity);
    controller.shutdown();
    run.await.map_err(failure)??;
    result
}

#[tokio::test]
async fn test_calls_verify_echo_and_retire_only_the_nominated_call() -> Result<(), ControlError> {
    let mut probes = tokio::task::JoinSet::new();
    for scenario in [
        Scenario::ReadOnly,
        Scenario::Echo,
        Scenario::Busy,
        Scenario::Unanswered,
        Scenario::Silent,
        Scenario::Wrong,
        Scenario::Interrupt,
    ] {
        probes.spawn(probe(scenario));
    }
    while let Some(finished) = probes.join_next().await {
        finished.map_err(failure)??;
    }
    Ok(())
}
