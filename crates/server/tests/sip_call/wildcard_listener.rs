use super::{
    answer_dialog_at, failure, final_response, finish_bye, invite_at,
    transfer_lifetime::{combine, finish},
    transfer_peer::{phones, Peer},
    transfer_signals::acknowledge,
    BranchNamespace,
};
use rsipstack::sip::{
    headers::untyped::ToTypedHeader, HeadersExt, Method, Request, Response, SipMessage, Uri,
};
use rusterisk_server::{media::MediaHub, signaling::Signaling, ControlError, Controller};
use rusterisk_test_support::Wait;
use std::{
    future::Future,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
};

// A host can route `0.0.0.0` to itself, so delivery alone would accept a wildcard address.
fn reachable(contact: &Uri, server: SocketAddr) -> Result<SocketAddr, ControlError> {
    let advertised = contact
        .host_with_port
        .to_string()
        .parse::<SocketAddr>()
        .map_err(failure)?;
    assert_eq!(advertised, server, "advertised Contact");
    Ok(advertised)
}

pub(super) async fn invitation(peer: &Peer) -> Result<Request, ControlError> {
    let mut bytes = vec![0; 16385];
    let size = Wait::Ready
        .bounded(peer.signal.peek(&mut bytes))
        .await
        .map_err(failure)?
        .map_err(failure)?;
    match SipMessage::try_from(&bytes[..size]).map_err(failure)? {
        SipMessage::Request(request) if request.method == Method::Invite => Ok(request),
        SipMessage::Request(_) | SipMessage::Response(_) => {
            Err(ControlError::Invalid("Expected an invitation"))
        }
    }
}

pub(super) async fn request(
    caller: &Peer,
    answer: &Response,
    server: SocketAddr,
    (sequence, method): (u32, Method),
) -> Result<(), ControlError> {
    let remote = answer
        .contact_header()
        .map_err(failure)?
        .typed()
        .map_err(failure)?
        .uri;
    let target = reachable(&remote, server)?;
    let branch = BranchNamespace::random()?.branch(sequence);
    let packet = format!("{method} {remote} SIP/2.0\r\nVia: SIP/2.0/UDP {};branch={branch};rport\r\nFrom: {}\r\nTo: {}\r\nCall-ID: {}\r\nCSeq: {sequence} {method}\r\nMax-Forwards: 70\r\nContent-Length: 0\r\n\r\n",
        caller.contact()?,
        answer.from_header().map_err(failure)?.value(),
        answer.to_header().map_err(failure)?.value(),
        answer.call_id_header().map_err(failure)?.value());
    caller
        .signal
        .send_to(packet.as_bytes(), target)
        .await
        .map_err(failure)?;
    Ok(())
}

async fn exercise([alice, bob]: [Peer; 2], server: SocketAddr) -> Result<(), ControlError> {
    invite_at(&alice.signal, server, alice.contact()?, alice.media()?).await?;
    let invite = invitation(&bob).await?;
    let contact = invite
        .contact_header()
        .map_err(failure)?
        .typed()
        .map_err(failure)?
        .uri;
    reachable(&contact, server)?;
    let via = invite
        .top_via_header()
        .map_err(failure)?
        .typed()
        .map_err(failure)?;
    assert_eq!(via.uri.host_with_port.to_string(), server.to_string());
    let from = invite
        .from_header()
        .map_err(failure)?
        .typed()
        .map_err(failure)?;
    let host = match server.ip() {
        IpAddr::V4(address) => address.to_string(),
        IpAddr::V6(address) => format!("[{address}]"),
    };
    assert_eq!(from.uri.host_with_port.to_string(), host);
    let (_media, _dialog, ack) =
        answer_dialog_at(&bob.signal, bob.contact()?, bob.media()?, Some("100")).await?;
    let answer = final_response(&alice.signal).await?;
    assert_eq!(answer.status_code.code(), 200);
    acknowledge(&bob.signal, &ack).await?;
    request(&alice, &answer, server, (2, Method::Ack)).await?;
    request(&alice, &answer, server, (3, Method::Bye)).await?;
    finish_bye(&bob.signal).await
}

/// Runs a server on a wildcard listener and gives two phones the address that reaches it.
pub(super) async fn with_phones<T>(
    wildcard: IpAddr,
    local: IpAddr,
    exercise: impl FnOnce([Peer; 2], SocketAddr) -> T,
) -> Result<(), ControlError>
where
    T: Future<Output = Result<(), ControlError>> + Send + 'static,
{
    let alice = Peer::bind(local, local).await?;
    let bob = Peer::bind(local, local).await?;
    let charlie = Peer::bind(local, local).await?;
    let mut config = phones(&bob, &charlie)?;
    config.transports[0].bind = SocketAddr::new(wildcard, 0);
    let (controller, runner, _effects) = Controller::new(config.clone(), 4);
    let (media, hub, notices) = MediaHub::new(4);
    let signaling = Signaling::bind(config, controller.clone(), runner, media, notices).await?;
    let listener = signaling.listeners()?[0].1;
    assert!(listener.ip().is_unspecified());
    let hub = tokio::spawn(hub.run(controller.shutdown_signal()));
    let signaling = tokio::spawn(signaling.run(controller.shutdown_signal()));
    let call = tokio::spawn(exercise(
        [alice, bob],
        SocketAddr::new(local, listener.port()),
    ));
    let mut result = finish(call).await;
    if result.is_ok() {
        result = Wait::Ready
            .bounded(controller.wait_until_idle())
            .await
            .map_err(|_| ControlError::Invalid("The hangup left a live call"))
            .and_then(std::convert::identity);
    }
    controller.shutdown();
    let (signaling, hub) = tokio::join!(finish(signaling), finish(hub));
    combine(combine(result, signaling), hub)
}

#[tokio::test]
async fn a_caller_hangs_up_through_the_address_a_wildcard_listener_advertises(
) -> Result<(), ControlError> {
    with_phones(
        Ipv4Addr::UNSPECIFIED.into(),
        Ipv4Addr::LOCALHOST.into(),
        exercise,
    )
    .await
}

#[tokio::test]
async fn an_ipv6_wildcard_listener_advertises_the_address_that_reaches_the_phone(
) -> Result<(), ControlError> {
    with_phones(
        Ipv6Addr::UNSPECIFIED.into(),
        Ipv6Addr::LOCALHOST.into(),
        exercise,
    )
    .await
}
