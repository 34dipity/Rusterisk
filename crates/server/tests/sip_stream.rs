use axum::{body::Body, http::Request};
use rsipstack::sip::{
    headers::{
        auth::{Algorithm, AuthQop},
        typed::WwwAuthenticate,
    },
    services::DigestGenerator,
    HeadersExt, Method, SipMessage, Uri,
};
use rusterisk_api::diagnosis::{EndpointDiagnosis, Registration};
use rusterisk_config::Config;
use rusterisk_server::{
    http::router, media::MediaHub, signaling::Signaling, ControlError, Controller,
};
use rusterisk_sip::{SipStreamDecoder, StreamItem};
use rusterisk_test_support::Wait;
use std::net::SocketAddr;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tower::ServiceExt;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

fn configuration() -> Result<Config, ControlError> {
    let mut config = Config::from_toml(
        r#"
sip = "127.0.0.1:0"
[management]
username = "reader"
password = "password"
read_only = true
[extensions.101]
username = "phone"
password = "test-password"
"#,
    )
    .map_err(failure)?;
    config.transports[0].protocol = rusterisk_config::Protocol::Tcp;
    Ok(config)
}

async fn receive(
    peer: &mut TcpStream,
    decoder: &mut SipStreamDecoder,
) -> Result<SipMessage, ControlError> {
    Wait::Ready
        .bounded(async {
            let mut byte = [0; 1];
            loop {
                if peer.read(&mut byte).await.map_err(failure)? == 0 {
                    return Err(ControlError::Adapter("Signaling peer closed".into()));
                }
                let (_, item) = decoder.push(&byte).map_err(failure)?;
                match item {
                    Some(StreamItem::Message(bytes)) => {
                        return SipMessage::try_from(bytes.as_slice()).map_err(failure)
                    }
                    Some(StreamItem::Crlf) | None => {}
                }
            }
        })
        .await
        .map_err(failure)?
}

fn register(local: SocketAddr, target: SocketAddr, serial: u32, authorization: &str) -> String {
    format!("REGISTER sip:{target} SIP/2.0\r\nVia: SIP/2.0/TCP {local};branch=z9hG4bK-register-{serial};rport\r\nFrom: <sip:phone@localhost>;tag=phone\r\nTo: <sip:phone@localhost>\r\nCall-ID: registration\r\nCSeq: {serial} REGISTER\r\nContact: <sip:phone@{local};transport=tcp>\r\nExpires: 120\r\nMax-Forwards: 70\r\n{authorization}Content-Length: 0\r\n\r\n")
}

async fn registered(
    peer: &mut TcpStream,
    target: SocketAddr,
    decoder: &mut SipStreamDecoder,
) -> Result<(), ControlError> {
    let local = peer.local_addr().map_err(failure)?;
    let initial = register(local, target, 1, "");
    peer.write_all(&initial.as_bytes()[..17])
        .await
        .map_err(failure)?;
    let mut byte = [0; 1];
    assert!(Wait::Quiet.bounded(peer.read(&mut byte)).await.is_err());
    peer.write_all(&initial.as_bytes()[17..])
        .await
        .map_err(failure)?;
    let SipMessage::Response(challenge) = receive(peer, decoder).await? else {
        return Err(ControlError::Unsupported);
    };
    assert_eq!(challenge.status_code.code(), 401);
    let challenge = WwwAuthenticate::parse(
        challenge
            .www_authenticate_header()
            .ok_or(ControlError::Capacity)?
            .value(),
    )
    .map_err(failure)?;
    let uri = Uri::try_from(format!("sip:{target}")).map_err(failure)?;
    let qop = AuthQop::Auth {
        cnonce: "stream-client".into(),
        nc: 1,
    };
    let digest = DigestGenerator {
        username: "phone",
        password: "test-password",
        nonce: &challenge.nonce,
        uri: &uri,
        realm: &challenge.realm,
        method: &Method::Register,
        qop: Some(&qop),
        algorithm: Algorithm::Md5,
    }
    .compute();
    let auth = format!("Authorization: Digest username=\"phone\", realm=\"{}\", nonce=\"{}\", uri=\"{uri}\", response=\"{digest}\", algorithm=MD5, qop=auth, cnonce=\"stream-client\", nc=00000001\r\n", challenge.realm, challenge.nonce);
    peer.write_all(register(local, target, 2, &auth).as_bytes())
        .await
        .map_err(failure)?;
    let SipMessage::Response(response) = receive(peer, decoder).await? else {
        return Err(ControlError::Unsupported);
    };
    assert_eq!(response.status_code.code(), 200);
    Ok(())
}

async fn state(controller: &Controller, expected: Registration) -> Result<(), ControlError> {
    Wait::Ready
        .bounded(async {
            loop {
                let request = Request::get("/rusterisk/diagnostics/endpoints/101")
                    .header("authorization", "Basic cmVhZGVyOnBhc3N3b3Jk")
                    .body(Body::empty())
                    .map_err(failure)?;
                let response = router(controller.clone())
                    .oneshot(request)
                    .await
                    .unwrap_or_else(|never| match never {});
                let bytes = axum::body::to_bytes(response.into_body(), 4096)
                    .await
                    .map_err(failure)?;
                let endpoint: EndpointDiagnosis = serde_json::from_slice(&bytes)?;
                if endpoint.registration == expected {
                    return Ok::<(), ControlError>(());
                }
            }
        })
        .await
        .map_err(failure)?
}

#[tokio::test]
async fn tcp_registration_uses_fragmented_messages_and_disconnect_releases_presence_and_listener(
) -> Result<(), ControlError> {
    let config = configuration()?;
    let (controller, runner, _effects) = Controller::new(config.clone(), 4);
    let (media, hub, notices) = MediaHub::new(4);
    let signaling = Signaling::bind(config, controller.clone(), runner, media, notices).await?;
    let address = signaling.listeners()?[0].1;
    let hub = tokio::spawn(hub.run(controller.shutdown_signal()));
    let signaling = tokio::spawn(signaling.run(controller.shutdown_signal()));
    let result = async {
        let mut peer = TcpStream::connect(address).await.map_err(failure)?;
        let mut decoder = SipStreamDecoder::new();
        registered(&mut peer, address, &mut decoder).await?;
        state(&controller, Registration::Present).await?;
        peer.write_all(b"\r\n\r\n").await.map_err(failure)?;
        let mut pong = [0; 2];
        Wait::Ready
            .bounded(peer.read_exact(&mut pong))
            .await
            .map_err(failure)?
            .map_err(failure)?;
        assert_eq!(pong, *b"\r\n");
        drop(peer);
        state(&controller, Registration::Absent).await?;
        Ok(())
    }
    .await;
    controller.shutdown();
    signaling.await.map_err(failure)??;
    hub.await.map_err(failure)?.map_err(failure)?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(failure)?;
    assert_eq!(listener.local_addr().map_err(failure)?, address);
    result
}
