use super::DirectoryReloadRequest;
use crate::{ControlError, Controller, Credentials, Runner};
use rusterisk_config::{Config, ConfigError};
use rusterisk_core::Wake;
use rusterisk_test_support::Wait;
use std::{future::Future, path::Path, sync::mpsc, time::Duration};
use tokio::{sync::oneshot, time::Instant};

const STARTING_ORIGIN: &str = "https://running.example";
const REPLACEMENT_ORIGIN: &str = "https://replacement.example";

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

fn require(condition: bool, message: &'static str) -> Result<(), ControlError> {
    condition
        .then_some(())
        .ok_or(ControlError::Invalid(message))
}

fn combine<T>(
    primary: Result<T, ControlError>,
    cleanup: Result<(), ControlError>,
) -> Result<T, ControlError> {
    match (primary, cleanup) {
        (primary, Ok(())) => primary,
        (Ok(_), Err(error)) => Err(error),
        (Err(primary), Err(cleanup)) => Err(failure(format!(
            "{primary}; configuration loader fixture cleanup failed: {cleanup}"
        ))),
    }
}

async fn bounded<T>(
    future: impl Future<Output = Result<T, ControlError>>,
) -> Result<T, ControlError> {
    Wait::Ready.bounded(future).await.map_err(failure)?
}

fn settings(password: &str, origin: &str) -> String {
    format!(
        r#"origins = ["{origin}"]
[management]
username = "writer"
password = "{password}"
[extensions.101]
password = "phone-password"
"#
    )
}

fn configuration(password: &str, origin: &str) -> Result<Config, ControlError> {
    Config::from_toml(&settings(password, origin)).map_err(failure)
}

struct Inputs {
    directory: tempfile::TempDir,
}

impl Inputs {
    fn new() -> Result<Self, ControlError> {
        let directory = tempfile::tempdir().map_err(failure)?;
        let prepared = std::fs::write(
            directory.path().join("rusterisk.toml"),
            settings("starting-password", STARTING_ORIGIN),
        )
        .map_err(failure);
        match prepared {
            Ok(()) => Ok(Self { directory }),
            Err(primary) => combine(Err(primary), directory.close().map_err(failure)),
        }
    }

    fn close(self, primary: Result<(), ControlError>) -> Result<(), ControlError> {
        combine(primary, self.directory.close().map_err(failure))
    }
}

fn checkpoint_failure(error: impl std::fmt::Display) -> ConfigError {
    ConfigError {
        file: "<loader fixture>".into(),
        line: 0,
        reason: format!("Owned loader checkpoint failed: {error}"),
    }
}

fn gated_load(
    entered: oneshot::Sender<()>,
    release: mpsc::Receiver<()>,
) -> impl FnOnce(&Path) -> Result<Config, ConfigError> + Send + 'static {
    move |directory| {
        entered.send(()).map_err(|()| {
            checkpoint_failure("fixture stopped before observing the started loader")
        })?;
        release
            .recv_timeout(Wait::Ready.duration())
            .map_err(checkpoint_failure)?;
        Config::load(directory)
    }
}

async fn entered(receiver: oneshot::Receiver<()>) -> Result<(), ControlError> {
    bounded(async { receiver.await.map_err(failure) }).await
}

async fn reap(runner: &mut Runner) -> Result<(), ControlError> {
    let mut result = Ok(());
    while let Some(completed) = runner.reload.loaders.join_next().await {
        result = combine(result, runner.loading_completed(completed));
    }
    result
}

#[tokio::test]
async fn a_cancelled_started_loader_keeps_admission_busy_until_it_is_reaped(
) -> Result<(), ControlError> {
    let inputs = Inputs::new()?;
    let result = async {
        let config = configuration("starting-password", STARTING_ORIGIN)?;
        let (_controller, mut runner, _effects) = Controller::new(config, 1);
        let (reply, caller) = oneshot::channel();
        let (started, observed) = oneshot::channel();
        let (release, waiting) = mpsc::sync_channel(1);
        runner.reload.begin_loading(
            inputs.directory.path().to_owned(),
            reply,
            gated_load(started, waiting),
        );
        let primary = async {
            entered(observed).await?;
            drop(caller);
            runner.tick_reload()?;
            let (reply, rejected) = oneshot::channel();
            runner
                .reload
                .begin_loading(inputs.directory.path().to_owned(), reply, Config::load);
            let rejected = bounded(async { rejected.await.map_err(failure) }).await?;
            require(
                rejected == Err(ControlError::Capacity),
                "Cancellation released admission before the started loader was reaped",
            )
        }
        .await;
        let primary = combine(primary, release.send(()).map_err(failure));
        let primary = combine(primary, bounded(reap(&mut runner)).await);
        let primary = primary.and_then(|()| {
            require(
                runner.reload.loaders.is_empty() && runner.reload.pending.is_none(),
                "Reaped cancelled load retained its pending ownership",
            )
        });
        let cleanup = runner
            .close_reload(Instant::now() + Duration::from_secs(5))
            .await;
        combine(primary, cleanup)
    }
    .await;
    inputs.close(result)
}

#[tokio::test(start_paused = true)]
async fn an_acknowledgement_step_reports_no_wake_beside_its_own_timeout() -> Result<(), ControlError>
{
    let config = configuration("starting-password", STARTING_ORIGIN)?;
    let (_controller, mut runner, _effects) = Controller::new(config, 1);
    let (reply, _caller) = oneshot::channel();
    runner.reload.pending = Some(super::Pending {
        reply,
        key: None,
        phase: super::Phase::Staging,
        deadline: Instant::now() + Duration::from_secs(10),
        barrier: false,
        reserved: false,
        failure: None,
    });
    assert_eq!(runner.wake()?, Wake::At(10_000));
    runner
        .reload
        .steps
        .spawn(std::future::pending::<super::Step>());
    assert_eq!(runner.wake()?, Wake::Idle);
    runner.reload.steps.abort_all();
    while runner.reload.steps.join_next().await.is_some() {}
    assert_eq!(runner.wake()?, Wake::At(10_000));
    runner.reload.pending()?.phase = super::Phase::Cancelling;
    assert_eq!(runner.wake()?, Wake::At(10_000));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_load_reports_no_wake_while_its_loader_runs() -> Result<(), ControlError> {
    let inputs = Inputs::new()?;
    let result = async {
        let config = configuration("starting-password", STARTING_ORIGIN)?;
        let (_controller, mut runner, _effects) = Controller::new(config, 1);
        let (reply, caller) = oneshot::channel();
        let (started, observed) = oneshot::channel();
        let (release, waiting) = mpsc::sync_channel(1);
        runner.reload.begin_loading(
            inputs.directory.path().to_owned(),
            reply,
            gated_load(started, waiting),
        );
        let primary = async {
            entered(observed).await?;
            require(
                runner.wake()? == Wake::At(10_000),
                "A running load reported no preparation deadline",
            )?;
            drop(caller);
            runner.tick_reload()?;
            require(
                runner.wake()? == Wake::Idle,
                "A cancelled load reported a wake that only its running loader can end",
            )
        }
        .await;
        let primary = combine(primary, release.send(()).map_err(failure));
        let primary = combine(primary, bounded(reap(&mut runner)).await);
        let cleanup = runner
            .close_reload(Instant::now() + Duration::from_secs(5))
            .await;
        combine(primary, cleanup)
    }
    .await;
    inputs.close(result)
}

#[tokio::test]
async fn close_reaps_the_started_loader_and_preserves_the_primary_failure(
) -> Result<(), ControlError> {
    let inputs = Inputs::new()?;
    let result = async {
        let config = configuration("starting-password", STARTING_ORIGIN)?;
        let (_controller, mut runner, _effects) = Controller::new(config, 1);
        let (reply, caller) = oneshot::channel();
        let (started, observed) = oneshot::channel();
        let (release, waiting) = mpsc::sync_channel(1);
        runner.reload.begin_loading(
            inputs.directory.path().to_owned(),
            reply,
            gated_load(started, waiting),
        );
        let primary = entered(observed).await;
        let expected = ControlError::Adapter("primary-before-loader-shutdown".into());
        runner.retain_reload_failure(&expected);
        let primary = {
            let closed = runner.close_reload(Instant::now() + Duration::from_secs(5));
            tokio::pin!(closed);
            let pending = require(
                futures_util::poll!(closed.as_mut()).is_pending(),
                "Control close completed before the started loader was reaped",
            );
            let primary = combine(primary, pending);
            let primary = combine(primary, release.send(()).map_err(failure));
            combine(primary, bounded(closed).await)
        };
        let acknowledged = bounded(async { caller.await.map_err(failure) }).await;
        let preserved = acknowledged.and_then(|result| {
            require(
                result == Err(expected),
                "Loader shutdown replaced the caller's primary failure",
            )
        });
        let primary = combine(primary, preserved);
        let primary = primary.and_then(|()| {
            require(
                runner.reload.loaders.is_empty(),
                "Control close left an owned loader unreaped",
            )
        });
        let cleanup = runner
            .close_reload(Instant::now() + Duration::from_secs(5))
            .await;
        combine(primary, cleanup)
    }
    .await;
    inputs.close(result)
}

#[tokio::test]
async fn directory_requests_use_current_credentials_origin_and_write_permission(
) -> Result<(), ControlError> {
    for (user, password, origin, expected) in [
        (
            "writer",
            "starting-password",
            REPLACEMENT_ORIGIN,
            ControlError::Unauthorized,
        ),
        (
            "writer",
            "replacement-password",
            STARTING_ORIGIN,
            ControlError::Forbidden,
        ),
        (
            "reader",
            "reader-password",
            REPLACEMENT_ORIGIN,
            ControlError::Forbidden,
        ),
        (
            "writer",
            "replacement-password",
            REPLACEMENT_ORIGIN,
            ControlError::Unsupported,
        ),
    ] {
        let starting = configuration("starting-password", STARTING_ORIGIN)?;
        let (_controller, mut runner, _effects) = Controller::new(starting, 1);
        let (reply, result) = oneshot::channel();
        let queued = DirectoryReloadRequest {
            credentials: Credentials::new(user.into(), password.into())?,
            origin: Some(origin.into()),
            reply,
        };
        runner.config = if user == "reader" {
            let text = settings(password, REPLACEMENT_ORIGIN).replace(
                "username = \"writer\"",
                "username = \"reader\"\nread_only = true",
            );
            Config::from_toml(&text).map_err(failure)?
        } else {
            configuration("replacement-password", REPLACEMENT_ORIGIN)?
        };
        runner.begin_directory_reload(queued);
        let result = bounded(async { result.await.map_err(failure) }).await?;
        require(
            result == Err(expected),
            "Directory reload ignored current authorization or unavailable-source semantics",
        )?;
        require(
            runner.reload.pending.is_none() && runner.reload.loaders.is_empty(),
            "Rejected directory request created loading or publication ownership",
        )?;
    }
    Ok(())
}

#[tokio::test]
async fn phone_route_preparation_does_not_require_a_storage_worker() -> Result<(), ControlError> {
    let config = Config::from_toml("sip = \"127.0.0.1:0\"\n[extensions.101]\npassword = \"test\"")
        .map_err(failure)?;
    let mut replacement =
        Config::from_toml("sip = \"127.0.0.1:0\"\n[extensions.102]\npassword = \"other\"")
            .map_err(failure)?;
    let (controller, runner, _effects) = Controller::new(config.clone(), 4);
    let (media, _hub, notices) = crate::media::MediaHub::new(4);
    let signaling =
        crate::signaling::Signaling::bind(config, controller.clone(), runner, media, notices)
            .await?;
    let (http, _http_receiver) = crate::reload::PublicationPort::channel();
    let (native, _native_receiver) = crate::reload::PublicationPort::channel();
    let preparation = signaling.native_preparation();
    let mut signaling =
        signaling.with_control(|control| control.with_reload(preparation, http, native));
    let result = bounded(async {
        let services = signaling
            .control_for_test()
            .check_replacement(&mut replacement)?;
        let prepared = super::prepare(replacement, services).await?;
        let routes = prepared.config.phone_routes();
        require(
            routes.ring("102").is_some() && routes.ring("101").is_none(),
            "The prepared routes do not match the replacement",
        )
    })
    .await;
    let stop = controller.shutdown_signal();
    controller.shutdown();
    combine(result, bounded(signaling.run(stop)).await)
}

fn pause_admissions(runner: &mut Runner) -> oneshot::Receiver<Result<(), ControlError>> {
    let (reply, caller) = oneshot::channel();
    runner.reload.pending = Some(super::Pending {
        reply,
        key: None,
        phase: super::Phase::Quiescing,
        deadline: Instant::now() + Duration::from_secs(10),
        barrier: true,
        reserved: false,
        failure: None,
    });
    caller
}

#[tokio::test(start_paused = true)]
async fn a_settings_barrier_blocks_storage_only_for_new_call_ids() -> Result<(), ControlError> {
    use super::super::{
        app_tests::desk,
        number_tests::{office, starts},
        CallCommand,
    };
    use rusterisk_api::calls::{CallId, CallRequest};

    let mut runner = office()?;
    let request = CallRequest {
        from: "101".into(),
        number: "102".into(),
    };
    let account = desk()?;
    let active = CallId::try_from("active".to_owned())?;
    let fresh = CallId::try_from("fresh".to_owned())?;
    runner.app_call(
        &account,
        active.clone(),
        CallCommand::Originate(request.clone()),
        0,
    )?;
    assert_eq!(starts(&mut runner).len(), 1);
    let _caller = pause_admissions(&mut runner);
    assert!(runner
        .prepare_call(account.clone(), active, request.clone())
        .is_ok());
    assert!(matches!(
        runner.prepare_call(account.clone(), fresh.clone(), request.clone()),
        Err(ControlError::Capacity)
    ));
    runner.reload.pending = None;
    assert!(runner.prepare_call(account, fresh, request).is_ok());
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_settings_barrier_keeps_an_earlier_destination_decision() -> Result<(), ControlError> {
    use super::super::{
        app_tests::desk,
        number_tests::{call, office, starts},
        CallCommand,
    };
    use rusterisk_api::calls::{CallEvent, CallState};

    let mut runner = office()?;
    let mut events = runner.open_app(&desk()?)?;
    assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
    runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    let choose = |runner: &mut Runner, destination: &str| {
        runner.app_call(
            &desk()?,
            call.id.clone(),
            CallCommand::Choose(destination.into()),
            1,
        )
    };
    let accepted = choose(&mut runner, "102")?;
    assert_eq!(accepted.state, CallState::Ringing);
    assert_eq!(starts(&mut runner).len(), 1);
    let _caller = pause_admissions(&mut runner);
    assert_eq!(choose(&mut runner, "102")?, accepted);
    assert!(matches!(
        choose(&mut runner, "101"),
        Err(ControlError::Forbidden)
    ));
    assert!(matches!(
        choose(&mut runner, "103"),
        Err(ControlError::Conflict("Destination already decided"))
    ));
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_reconnect_during_reload_never_reopens_a_disconnected_offer() -> Result<(), ControlError>
{
    use super::super::{
        app_tests::desk,
        number_tests::{call, office, starts},
        CallCommand,
    };
    use rusterisk_api::calls::{CallEvent, CallState};

    for hangup in [false, true] {
        let mut runner = office()?;
        let mut events = runner.open_app(&desk()?)?;
        assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
        let key = runner.incoming_call(call("gateway", "5550100")?, 0)??;
        let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
            return Err(ControlError::Invalid("Missing incoming call"));
        };
        let mut caller = pause_admissions(&mut runner);
        drop(events);
        let mut replacement = runner.open_app_at(&desk()?, 1)?;
        let routing = runner.app_call(&desk()?, call.id.clone(), CallCommand::Get, 1)?;
        assert_eq!(routing.id, call.id);
        assert_eq!(routing.state, CallState::Routing);
        assert_eq!(routing.destination.as_deref(), Some("600"));
        let Ok(CallEvent::Snapshot { calls }) = replacement.try_recv() else {
            return Err(ControlError::Invalid("Missing call snapshot"));
        };
        assert_eq!(calls, [routing]);
        assert!(matches!(
            runner.app_call(&desk()?, call.id, CallCommand::Choose("102".into()), 2),
            Err(ControlError::Conflict(_))
        ));
        assert!(starts(&mut runner).is_empty());
        if hangup {
            runner.apply_signal(crate::Signal::Terminated { key, cause: 16 }, 3)?;
        }
        runner.finish_replacement()?;
        caller.try_recv().map_err(failure)??;
        runner.settle(4)?;
        assert_eq!(starts(&mut runner).len(), if hangup { 0 } else { 2 });
        runner.settle(5_000)?;
        assert!(starts(&mut runner).is_empty());
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_silent_app_sees_its_fallback_while_publication_delays_the_phones(
) -> Result<(), ControlError> {
    use super::super::{
        app_tests::desk,
        number_tests::{call, office, starts},
        CallCommand,
    };
    use rusterisk_api::calls::{CallEvent, CallState};
    use tokio::sync::mpsc::error::TryRecvError;

    let mut runner = office()?;
    let mut events = runner.open_app(&desk()?)?;
    assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
    runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    let mut caller = pause_admissions(&mut runner);
    let publication = runner.reload_wake()?;
    assert_eq!(runner.wake()?, Wake::At(5_000));
    runner.settle(4_999)?;
    assert_eq!(events.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(runner.wake()?, Wake::At(5_000));
    runner.settle(5_000)?;
    let routing = runner.app_call(&desk()?, call.id, CallCommand::Get, 5_000)?;
    assert_eq!(routing.state, CallState::Routing);
    assert_eq!(routing.destination.as_deref(), Some("600"));
    assert_eq!(events.try_recv(), Ok(CallEvent::Updated { call: routing }));
    assert_eq!(runner.wake()?, publication);
    runner.settle(5_001)?;
    assert_eq!(events.try_recv(), Err(TryRecvError::Empty));
    assert!(starts(&mut runner).is_empty());
    runner.finish_replacement()?;
    caller.try_recv().map_err(failure)??;
    assert_eq!(runner.wake()?, Wake::Now);
    runner.settle(5_002)?;
    assert_eq!(starts(&mut runner).len(), 2);
    assert_eq!(runner.wake()?, Wake::At(20_000));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn the_settings_barrier_defers_invitations_but_keeps_the_app_deadline(
) -> Result<(), ControlError> {
    use super::super::{
        app_tests::desk,
        number_tests::{call, office, starts},
        CallCommand,
    };
    use rusterisk_api::calls::{CallEvent, CallState};
    use tokio::sync::mpsc::error::TryRecvError;

    let mut runner = office()?;
    let mut events = runner.open_app(&desk()?)?;
    assert!(matches!(events.try_recv(), Ok(CallEvent::Snapshot { .. })));
    runner.incoming_call(call("gateway", "5550100")?, 0)??;
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing incoming call"));
    };
    let mut caller = pause_admissions(&mut runner);
    let choose = |runner: &mut Runner, now| {
        runner.app_call(
            &desk()?,
            call.id.clone(),
            CallCommand::Choose("102".into()),
            now,
        )
    };
    assert!(matches!(
        choose(&mut runner, 4_999),
        Err(ControlError::Capacity)
    ));
    assert!(matches!(
        choose(&mut runner, 5_000),
        Err(ControlError::Conflict(_))
    ));
    let routing = runner.app_call(&desk()?, call.id.clone(), CallCommand::Get, 5_000)?;
    assert_eq!(routing.state, CallState::Routing);
    assert_eq!(routing.destination.as_deref(), Some("600"));
    assert_eq!(events.try_recv(), Ok(CallEvent::Updated { call: routing }));
    assert!(matches!(
        choose(&mut runner, 5_000),
        Err(ControlError::Conflict(_))
    ));
    assert_eq!(events.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(runner.control.call_slots().active, 1);
    assert!(starts(&mut runner).is_empty());
    runner.finish_replacement()?;
    caller.try_recv().map_err(failure)??;
    runner.settle(5_000)?;
    assert_eq!(starts(&mut runner).len(), 2);
    let ringing = runner.app_call(&desk()?, call.id, CallCommand::Get, 5_000)?;
    assert_eq!(ringing.state, CallState::Ringing);
    assert_eq!(events.try_recv(), Ok(CallEvent::Updated { call: ringing }));
    runner.settle(5_001)?;
    assert!(starts(&mut runner).is_empty());
    assert_eq!(events.try_recv(), Err(TryRecvError::Empty));
    Ok(())
}
