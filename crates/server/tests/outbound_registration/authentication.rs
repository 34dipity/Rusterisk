use super::{
    failure, finish, outcome,
    registrar::{refresh, Scope},
    settings,
};
use rusterisk_config::RegistrationAddress;
use rusterisk_server::{media::MediaHub, signaling::Signaling, ControlError, Controller};
use tokio::net::UdpSocket;

#[tokio::test]
async fn configured_udp_registration_authenticates_and_refreshes_its_own_contact(
) -> Result<(), ControlError> {
    registration_flow(Scope::Origin).await
}

#[tokio::test]
async fn proxy_challenges_refresh_the_registered_contact_with_an_independent_scope(
) -> Result<(), ControlError> {
    registration_flow(Scope::Proxy).await
}

async fn registration_flow(scope: Scope) -> Result<(), ControlError> {
    let peer = UdpSocket::bind("127.0.0.1:0").await.map_err(failure)?;
    let remote = peer.local_addr().map_err(failure)?;
    let mut config = settings(remote)?;
    config
        .registrations
        .first_mut()
        .ok_or(ControlError::Capacity)?
        .client_uri = RegistrationAddress::parse("sip:line@provider.example").map_err(failure)?;
    let (controller, runner, _effects) = Controller::new(config.clone(), 16);
    let (media, _hub, notices) = MediaHub::new(16);
    let signaling = Signaling::bind(config, controller.clone(), runner, media, notices).await?;
    let stopped = controller.shutdown_signal();
    let signaling = tokio::spawn(signaling.run(stopped));
    let result = refresh(&peer, scope).await;
    controller.shutdown();
    let signaling_result = finish(signaling).await;
    outcome(result, signaling_result)
}
