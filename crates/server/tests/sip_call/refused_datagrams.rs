use super::{
    failure, response,
    transfer_lifetime::{combine, finish},
    transfer_peer::{phones, Peer},
};
use rusterisk_server::{media::MediaHub, signaling::Signaling, ControlError, Controller};
use rusterisk_sip::MAX_MESSAGE;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
// macOS limits each datagram of a new socket to this size.
const SMALLEST_LIMIT: usize = 9216;

fn options(local: SocketAddr, server: SocketAddr, serial: u8, size: usize) -> String {
    let packet = |padding: &str| {
        format!("OPTIONS sip:{server} SIP/2.0\r\nVia: SIP/2.0/UDP {local};branch=z9hG4bK-options-{serial};rport;padding=a{padding}\r\nFrom: <sip:stranger@{local}>;tag=stranger\r\nTo: <sip:{server}>\r\nCall-ID: options-{serial}@{local}\r\nCSeq: {serial} OPTIONS\r\nMax-Forwards: 70\r\nContent-Length: 0\r\n\r\n")
    };
    packet(&"a".repeat(size.saturating_sub(packet("").len())))
}

async fn exercise(stranger: Peer, server: SocketAddr) -> Result<(), ControlError> {
    let local = stranger.contact()?;
    // The reply adds parameters and header fields, so it exceeds the limit that the request just fits.
    let mut sent = false;
    for size in [MAX_MESSAGE, SMALLEST_LIMIT] {
        let request = options(local, server, 1, size);
        assert_eq!(request.len(), size);
        if stranger
            .signal
            .send_to(request.as_bytes(), server)
            .await
            .is_ok()
        {
            sent = true;
            break;
        }
    }
    assert!(sent);
    stranger
        .signal
        .send_to(options(local, server, 2, 0).as_bytes(), server)
        .await
        .map_err(failure)?;
    let reply = response(&stranger.signal).await?;
    assert!(reply.to_string().contains("CSeq: 2 OPTIONS"));
    Ok(())
}

#[tokio::test]
async fn a_reply_that_exceeds_the_datagram_limit_leaves_the_server_answering(
) -> Result<(), ControlError> {
    let [alice, bob, stranger] = [
        Peer::bind(LOCAL, LOCAL).await?,
        Peer::bind(LOCAL, LOCAL).await?,
        Peer::bind(LOCAL, LOCAL).await?,
    ];
    let config = phones(&alice, &bob)?;
    let (controller, runner, _effects) = Controller::new(config.clone(), 4);
    let (media, hub, notices) = MediaHub::new(4);
    let signaling = Signaling::bind(config, controller.clone(), runner, media, notices).await?;
    let server = signaling.listeners()?[0].1;
    let hub = tokio::spawn(hub.run(controller.shutdown_signal()));
    let signaling = tokio::spawn(signaling.run(controller.shutdown_signal()));
    let result = finish(tokio::spawn(exercise(stranger, server))).await;
    controller.shutdown();
    let (signaling, hub) = tokio::join!(finish(signaling), finish(hub));
    combine(combine(result, signaling), hub)
}
