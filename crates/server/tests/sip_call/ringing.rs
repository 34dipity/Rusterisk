use super::{
    failure, final_response, invite_at,
    transfer_lifetime::{combine, finish},
    transfer_peer::{phones, Peer},
    wire::{receive, reply, response},
};
use rsipstack::sip::{HeadersExt, Method};
use rusterisk_server::{media::MediaHub, signaling::Signaling, ControlError, Controller};
use rusterisk_test_support::Wait;
use std::net::{Ipv4Addr, SocketAddr};

async fn exercise([alice, bob]: [Peer; 2], server: SocketAddr) -> Result<(), ControlError> {
    invite_at(&alice.signal, server, alice.contact()?, alice.media()?).await?;
    let (invite, _) = receive(&bob.signal, Method::Invite).await?;
    let to = invite.to_header().map_err(failure)?.value();
    let tagged = format!("{to};tag=phone");
    let answer = async |status, to| {
        let packet = reply(&invite, status, to, "", "")?;
        bob.signal
            .send_to(packet.as_bytes(), server)
            .await
            .map_err(failure)
    };
    answer("100 Trying", to).await?;
    answer("180 Ringing", &tagged).await?;
    while response(&alice.signal).await?.status_code.code() != 180 {}
    answer("486 Busy Here", &tagged).await?;
    receive(&bob.signal, Method::Ack).await?;
    final_response(&alice.signal).await?;
    Ok(())
}

#[tokio::test]
async fn a_caller_hears_ringing_from_a_phone_that_sent_trying_first() -> Result<(), ControlError> {
    let local = Ipv4Addr::LOCALHOST.into();
    let alice = Peer::bind(local, local).await?;
    let bob = Peer::bind(local, local).await?;
    let charlie = Peer::bind(local, local).await?;
    let config = phones(&bob, &charlie)?;
    let (controller, runner, _effects) = Controller::new(config.clone(), 4);
    let (media, hub, notices) = MediaHub::new(4);
    let signaling = Signaling::bind(config, controller.clone(), runner, media, notices).await?;
    let server = signaling.listeners()?[0].1;
    let hub = tokio::spawn(hub.run(controller.shutdown_signal()));
    let signaling = tokio::spawn(signaling.run(controller.shutdown_signal()));
    let mut result = finish(tokio::spawn(exercise([alice, bob], server))).await;
    if result.is_ok() {
        result = Wait::Ready
            .bounded(controller.wait_until_idle())
            .await
            .map_err(|_| ControlError::Invalid("The refused call stayed live"))
            .and_then(std::convert::identity);
    }
    controller.shutdown();
    let (signaling, hub) = tokio::join!(finish(signaling), finish(hub));
    combine(combine(result, signaling), hub)
}
