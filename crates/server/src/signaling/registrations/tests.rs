use super::{Registrations, State};
use crate::ControlError;
use rusterisk_config::{Config, MAX_REGISTRATIONS};
mod current_flow;
mod dns;
mod generations;
mod minimum_expiration;
mod pacing;
mod peer_waits;
mod publication_barrier;
mod refused;
mod retirement;
mod retry;
mod reuse;
mod reuse_capacity;
mod service_unavailable;
mod stream;
mod stream_deadlines;
mod stream_lifetime;
mod tls;

pub(super) fn config(peers: &[&str], delay: u32) -> Result<Config, ControlError> {
    use rusterisk_config::{Protocol, RegistrarUri, Registration, RegistrationAddress};
    let mut config = Config::from_toml(
        "sip = '127.0.0.1:0'\n[extensions.101]\nusername = 'account'\npassword = 'sample'",
    )
    .map_err(super::failure)?;
    config.auth[0].realm.clear();
    for (index, peer) in peers.iter().enumerate() {
        config.registrations.push(Registration {
            name: format!("provider-{index}"),
            transport: config.transports[0].name.clone(),
            outbound_auth: config.auth[0].name.clone(),
            server_uri: RegistrarUri::parse(Protocol::Udp, &format!("sip:{peer}"))
                .map_err(super::failure)?,
            client_uri: RegistrationAddress::parse(&format!("sip:account{index}@provider.example"))
                .map_err(super::failure)?,
            expiration: 3600,
            contact_user: "s".into(),
            retry_interval: 60,
            forbidden_retry_interval: 0,
            fatal_retry_interval: 0,
            max_retries: 10,
            max_random_initial_delay: delay,
            auth_rejection_permanent: true,
        });
    }
    Ok(config)
}

pub(in crate::signaling) fn stream_registration(
    protocol: rusterisk_config::Protocol,
    uri: &str,
) -> Result<Config, ControlError> {
    use rusterisk_config::{Protocol, RegistrarUri, RegistrationAddress};
    let mut config = config(&["127.0.0.1:5070"], 0)?;
    config.auth[0].realm = "rusterisk".into();
    config.transports[0].protocol = protocol;
    let registration = &mut config.registrations[0];
    registration.name = "provider".into();
    registration.server_uri = RegistrarUri::parse(protocol, uri).map_err(super::failure)?;
    let scheme = if protocol == Protocol::Tls {
        "sips"
    } else {
        "sip"
    };
    registration.client_uri =
        RegistrationAddress::parse(&format!("{scheme}:account@provider.test"))
            .map_err(super::failure)?;
    registration.contact_user = "line".into();
    Ok(config)
}

#[test]
fn initial_delay_follows_the_reference_one_second_floor_and_configured_maximum(
) -> Result<(), ControlError> {
    for delay in [0, 1, 10, u32::MAX] {
        let config = config(&["127.0.0.2:5070"], delay)?;
        let manager = Registrations::new(&config)?;
        let Some(client) = manager.clients.first() else {
            return Err(ControlError::Capacity);
        };
        let (State::Waiting { at } | State::Ready { at, .. }) = client.state else {
            return Err(ControlError::Invalid("Expected initial registration delay"));
        };
        assert!((1000..=u64::from(delay.max(1)) * 1000).contains(&at));
    }
    Ok(())
}

#[test]
fn the_manager_capacity_is_checked_before_allocating_client_work() -> Result<(), ControlError> {
    let peers = ["127.0.0.2:5070"; MAX_REGISTRATIONS];
    let mut config = config(&peers, 0)?;
    assert_eq!(
        Registrations::new(&config)?.clients.len(),
        MAX_REGISTRATIONS
    );
    let mut extra = config
        .registrations
        .first()
        .ok_or(ControlError::Capacity)?
        .clone();
    extra.name = "overflow".into();
    config.registrations.push(extra);
    assert!(matches!(
        Registrations::new(&config),
        Err(ControlError::Capacity)
    ));
    Ok(())
}

#[test]
fn round_robin_preserves_same_registrar_serialization_until_transaction_settlement(
) -> Result<(), ControlError> {
    let config = config(&["127.0.0.2:5070", "127.0.0.2:5070", "127.0.0.3:5070"], 0)?;
    let mut manager = Registrations::new(&config)?;
    let local = Some("127.0.0.1:5068".parse().map_err(super::failure)?);
    assert_eq!(manager.select(1000), Some(0));
    assert!(manager.poll(0, local, 1000)?.is_some());
    assert_eq!(manager.select(1000), Some(2));
    assert!(manager.poll(2, local, 1000)?.is_some());
    assert_eq!(manager.select(1000), None);
    assert_eq!(manager.select(33_000), Some(0));
    assert!(manager.poll(0, local, 33_000)?.is_none());
    assert_eq!(manager.select(33_000), Some(1));
    assert!(manager.poll(1, local, 33_000)?.is_some());
    Ok(())
}

#[test]
fn cancellation_stops_unsent_and_transmitted_registration_clients() -> Result<(), ControlError> {
    let config = config(&["127.0.0.2:5070", "127.0.0.3:5070"], 0)?;
    let mut manager = Registrations::new(&config)?;
    let local = Some("127.0.0.1:5068".parse().map_err(super::failure)?);
    assert_eq!(manager.select(1000), Some(0));
    assert!(manager.poll(0, local, 1000)?.is_some());
    manager.cancel();
    assert_eq!(manager.select(u64::MAX), None);
    assert!(manager
        .clients
        .iter()
        .all(|client| matches!(client.state, State::Stopped)));
    Ok(())
}
