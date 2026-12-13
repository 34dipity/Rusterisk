use super::{
    failure,
    transfer_lifetime::{combine, finish},
    transfer_peer::Peer,
    transfer_signals as signals,
};
use rusterisk_server::{media::MediaHub, signaling::Signaling, ControlError, Controller};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use tokio::{net::UdpSocket, sync::mpsc};
#[path = "exercise.rs"]
mod exercise;
#[path = "reference.rs"]
mod reference;
use exercise::{Departure, ObservedTransfer};
use signals::RequestRoute;

#[tokio::test]
async fn blind_transfer_waits_for_an_answer_before_releasing_the_source() -> Result<(), ControlError>
{
    let observed = native_transfer(Departure::Server).await?;
    assert!(observed.initial_before_answer);
    assert!(!observed.server_bye_before_answer);
    Ok(())
}

#[tokio::test]
async fn transferor_bye_after_refer_acceptance_keeps_target_audio_and_notifications(
) -> Result<(), ControlError> {
    native_transfer(Departure::Transferor).await.map(|_| ())
}

#[tokio::test]
#[ignore = "Requires the isolated Asterisk 22.9.0 reference."]
async fn reference_blind_transfer_matches_native_received_audio() -> Result<(), ControlError> {
    let native = native_transfer(Departure::Transferor).await?;
    let reference = reference::compare().await?;
    println!("Observed transfer: native event={:?}, initial_before_answer={}, server_bye_before_answer={}; Asterisk event={:?}, initial_before_answer={}, server_bye_before_answer={}", native.event, native.initial_before_answer, native.server_bye_before_answer, reference.event, reference.initial_before_answer, reference.server_bye_before_answer);
    Ok(())
}

pub(super) async fn registered(
    peers: [Peer; 3],
    target: SocketAddr,
    ports: mpsc::Sender<SocketAddr>,
) -> Result<(), ControlError> {
    let observed = exercise::run(
        peers,
        target,
        ports,
        Departure::Server,
        RequestRoute::Direct(target),
    )
    .await?;
    assert!(observed.initial_before_answer);
    assert!(!observed.server_bye_before_answer);
    Ok(())
}

async fn native_transfer(departure: Departure) -> Result<ObservedTransfer, ControlError> {
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let alice = Peer::bind(ip, ip).await?;
    let bob = Peer::bind(ip, ip).await?;
    let charlie = Peer::bind(ip, ip).await?;
    let config = super::transfer_peer::phones(&bob, &charlie)?;
    let (controller, runner, _effects) = Controller::new(config.clone(), 4);
    let (media, hub, notices) = MediaHub::new(4);
    let signaling = Signaling::bind(config, controller.clone(), runner, media, notices).await?;
    let target = signaling.listeners()?[0].1;
    let mut addresses = Vec::with_capacity(16);
    addresses.push(target);
    for peer in [&alice, &bob, &charlie] {
        addresses.extend(peer.addresses()?);
    }
    let hub = tokio::spawn(hub.run(controller.shutdown_signal()));
    let signaling = tokio::spawn(signaling.run(controller.shutdown_signal()));
    let (media_ports, mut server_ports) = mpsc::channel(3);
    let exchange = tokio::spawn(exercise::run(
        [alice, bob, charlie],
        target,
        media_ports,
        departure,
        RequestRoute::Direct(target),
    ));
    let mut result = finish(exchange).await;
    if result.is_ok() {
        let released = rusterisk_test_support::Wait::Ready
            .bounded(controller.wait_until_idle())
            .await
            .map_err(|_| ControlError::Invalid("Direct transfer left a live call"))
            .and_then(std::convert::identity);
        result = combine(result, released);
    }
    controller.shutdown();
    let (signaling, hub) = tokio::join!(finish(signaling), finish(hub));
    result = combine(
        result,
        signaling.map_err(|error| failure(format!("signaling shutdown: {error}"))),
    );
    result = combine(
        result,
        hub.map_err(|error| failure(format!("media shutdown: {error}"))),
    );
    for _ in 0..3 {
        match server_ports.try_recv() {
            Ok(address) => {
                addresses.push(address);
                match address.port().checked_add(1) {
                    Some(port) => addresses.push(SocketAddr::new(address.ip(), port)),
                    None => result = combine(result, Err(ControlError::Capacity)),
                }
            }
            Err(mpsc::error::TryRecvError::Disconnected) => break,
            Err(error) => {
                result = combine(result, Err(failure(error)));
                break;
            }
        }
    }
    let mut rebound = Vec::with_capacity(addresses.len());
    for address in addresses {
        match UdpSocket::bind(address).await {
            Ok(socket) => rebound.push(socket),
            Err(error) => {
                result = combine(result, Err(failure(format!("rebind {address}: {error}"))))
            }
        }
    }
    result
}
