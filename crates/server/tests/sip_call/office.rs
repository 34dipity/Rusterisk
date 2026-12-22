use super::{combine, failure, CallPath, Phones};
use rusterisk_config::Config;
use rusterisk_server::{runtime::Server, ControlError};
use rusterisk_test_support::Wait;
use std::{net::Ipv4Addr, path::Path};

#[path = "transfer_recovery.rs"]
pub(super) mod recovery;

async fn exercise(path: CallPath) -> Result<(), ControlError> {
    run(std::convert::identity, async |phones, config, target| {
        phones.exercise(config, target, path, 603).await
    })
    .await
}

async fn run(
    configure: impl FnOnce(String) -> String,
    trial: impl AsyncFnOnce(&Phones, &Config, std::net::SocketAddr) -> Result<(), ControlError>,
) -> Result<(), ControlError> {
    run_with_capacity(16, Wait::Scenario, configure, trial).await
}

async fn run_with_capacity(
    capacity: usize,
    limit: Wait,
    configure: impl FnOnce(String) -> String,
    trial: impl AsyncFnOnce(&Phones, &Config, std::net::SocketAddr) -> Result<(), ControlError>,
) -> Result<(), ControlError> {
    let ip = Ipv4Addr::LOCALHOST.into();
    let phones = Phones::bind(ip, ip).await?;
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/office/rusterisk.toml");
    let text =
        std::fs::read_to_string(&file).map_err(|e| failure(format!("{}: {e}", file.display())))?;
    let text = text.replace("127.0.0.1:5070", &phones.gateway.contact()?.to_string());
    let mut config = Config::from_toml(&configure(text)).map_err(ControlError::Configuration)?;
    assert!(!config.http_enabled());
    config.transports[0].bind.set_port(0);
    config.rtp.start = 0;
    config.rtp.end = 0;
    let data = tempfile::tempdir().map_err(failure)?;
    let server = Server::bind(config.clone(), capacity, data.path().into()).await?;
    assert!(matches!(
        server.local_addr(),
        Err(ControlError::Unsupported)
    ));
    let target = server.sip_listeners()?[0].1;
    let controller = server.controller();
    let serving = tokio::spawn(server.run());
    let result = limit
        .bounded(trial(&phones, &config, target))
        .await
        .map_err(failure)
        .and_then(std::convert::identity);
    let idle = Wait::Ready
        .bounded(controller.wait_until_idle())
        .await
        .map_err(failure)
        .and_then(std::convert::identity);
    let result = combine(result, idle);
    controller.shutdown();
    let stopped = Wait::Shutdown
        .bounded(serving)
        .await
        .map_err(failure)?
        .map_err(failure)?;
    let result = combine(result, stopped);
    let result = combine(
        result,
        super::super::released_addresses::rebind([target]).await,
    );
    combine(result, data.close().map_err(failure))
}

#[tokio::test]
async fn registered_phones_exchange_audio_without_http() -> Result<(), ControlError> {
    exercise(CallPath::RegisteredExtensions).await
}

#[tokio::test]
async fn answer_cancel_hold_and_busy_forwarding_work_without_http() -> Result<(), ControlError> {
    exercise(CallPath::IncomingTrunk).await
}

#[tokio::test]
async fn a_permitted_external_number_exchanges_audio_without_http() -> Result<(), ControlError> {
    exercise(CallPath::OutgoingTrunk).await
}

#[tokio::test]
async fn a_gateway_reaches_a_phone_by_the_name_in_its_route() -> Result<(), ControlError> {
    run(
        |text| {
            format!("{text}\n[[routes]]\nfrom = [\"gateway\"]\nnumber = \"home\"\ndestination = \"101\"\n")
        },
        async |phones, config, target| {
            let alice = super::account(config, "alice")?;
            super::contact(&phones.alice, alice, target, 300).await?;
            let called = super::call(
                target,
                &phones.gateway,
                super::account(config, "gateway")?,
                "home",
                &phones.alice,
                "alice",
            )
            .await;
            combine(
                called,
                super::contact(&phones.alice, alice, target, 0).await,
            )
        },
    )
    .await
}

#[tokio::test]
async fn three_slots_carry_received_audio_after_a_group_times_out() -> Result<(), ControlError> {
    run_with_capacity(
        3,
        Wait::Scenario,
        |text| text.replace("timeout = 15", "timeout = 1"),
        async |phones, config, target| phones.unanswered(config, target, 1).await,
    )
    .await
}

#[tokio::test]
async fn three_slots_carry_received_audio_after_both_phones_report_busy() -> Result<(), ControlError>
{
    run_with_capacity(
        3,
        Wait::Scenario,
        std::convert::identity,
        async |phones, config, target| {
            let desks = [
                (&phones.alice, super::account(config, "alice")?),
                (&phones.bob, super::account(config, "bob")?),
            ];
            for (phone, auth) in desks {
                super::contact(phone, auth, target, 300).await?;
            }
            let mut result = phones.reception_fallback(config, target).await;
            for (phone, auth) in desks {
                result = combine(result, super::contact(phone, auth, target, 0).await);
            }
            result
        },
    )
    .await
}
