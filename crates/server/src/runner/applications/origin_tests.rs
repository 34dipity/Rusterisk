use super::{CallCommand, SavedOrigin};
use crate::runner::{
    app_tests::desk,
    number_tests::{office, starts},
};
use crate::ControlError;
use rusterisk_api::calls::{CallId, CallRequest, CallState};

fn from_101(number: &str) -> CallRequest {
    CallRequest {
        from: "101".into(),
        number: number.into(),
    }
}

#[test]
fn preparing_a_call_reuses_the_strings_received_by_the_control_turn() -> Result<(), ControlError> {
    let mut runner = office()?;
    let credentials = desk()?;
    let id = CallId::try_from("one-request".to_owned())?;
    let request = from_101("102");
    let app = credentials.username.as_ptr();
    let call = id.as_str().as_ptr();
    let source = request.from.as_ptr();
    let number = request.number.as_ptr();
    let (reply, mut result) = tokio::sync::oneshot::channel();
    runner.request(
        crate::runner::Request::PrepareCall {
            credentials,
            id,
            request,
            reply,
        },
        0,
    )?;
    let _prepared = result
        .try_recv()
        .map_err(|_| ControlError::Invalid("Missing preparation"))??;
    let [pending] = runner.apps.preparing.as_slice() else {
        return Err(ControlError::Invalid("Expected one preparation"));
    };
    let super::OriginPermit::Prepared { key, request } = &pending.permit else {
        return Err(ControlError::Invalid("Expected a live permit"));
    };
    assert_eq!(key.1.as_str().as_ptr(), call);
    assert_eq!(request.from.as_ptr(), source);
    assert_eq!(request.number.as_ptr(), number);
    assert_eq!(key.0.as_ptr(), app);
    Ok(())
}

#[test]
fn a_competing_number_cannot_take_a_call_id_during_storage() -> Result<(), ControlError> {
    let mut runner = office()?;
    let account = desk()?;
    let id = CallId::try_from("preparing".to_owned())?;
    let request = from_101("102");
    let super::CallPreparation::Reserve(_, permit) =
        runner.prepare_call(account.clone(), id.clone(), request.clone())?
    else {
        return Err(ControlError::Invalid("Unexpected call result"));
    };
    let competing = from_101("103");
    assert!(matches!(
        runner.prepare_call(account.clone(), id.clone(), competing),
        Err(ControlError::Conflict(_))
    ));
    assert!(starts(&mut runner).is_empty());
    let reserved = CallCommand::Reserved {
        request,
        reservation: super::OriginReservation::New,
        permit,
    };
    let call = runner.app_call(&account, id, reserved, 1)?;
    assert_eq!(call.number, "102");
    assert_eq!(starts(&mut runner).len(), 1);
    Ok(())
}

#[test]
fn only_the_runner_that_prepared_the_request_can_accept_its_receipt() -> Result<(), ControlError> {
    let mut first = office()?;
    let mut second = office()?;
    let account = desk()?;
    let id = CallId::try_from("identical".to_owned())?;
    let request = from_101("102");
    let super::CallPreparation::Reserve(_, permit) =
        first.prepare_call(account.clone(), id.clone(), request.clone())?
    else {
        return Err(ControlError::Invalid("Expected a pending call"));
    };
    let _local = second.prepare_call(account.clone(), id.clone(), request.clone())?;
    let receipt = CallCommand::Reserved {
        request,
        reservation: super::OriginReservation::New,
        permit,
    };
    let result = second.app_call(&account, id, receipt, 1);
    assert!(
        matches!(result, Err(ControlError::Conflict(_))),
        "{result:?}"
    );
    assert!(starts(&mut second).is_empty());
    assert_eq!(second.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn a_storage_reply_cannot_authorize_a_different_app_or_call_id() -> Result<(), ControlError> {
    use crate::runner::number_tests::OFFICE;
    let settings = format!(
        r#"{OFFICE}
[applications.support]
password = "support-pass"
destinations = ["102"]
originate_from = ["101"]
"#
    );
    let config =
        rusterisk_config::Config::from_toml(&settings).map_err(ControlError::Configuration)?;
    let mut runner = crate::Controller::new(config, 4).1.compose();
    let desk = desk()?;
    let support = crate::Credentials::new("support".into(), "support-pass".into())?;
    let original = CallId::try_from("general".to_owned())?;
    let other = CallId::try_from("other".to_owned())?;
    let request = from_101("102");
    for (app, id) in [(&desk, other), (&support, original.clone())] {
        let super::CallPreparation::Reserve(_, permit) =
            runner.prepare_call(desk.clone(), original.clone(), request.clone())?
        else {
            return Err(ControlError::Invalid("Unexpected call result"));
        };
        let reserved = CallCommand::Reserved {
            request: request.clone(),
            reservation: super::OriginReservation::New,
            permit,
        };
        let result = runner.app_call(app, id, reserved, 1);
        assert!(
            matches!(result, Err(ControlError::Conflict(_))),
            "{result:?}"
        );
        assert!(starts(&mut runner).is_empty());
        assert_eq!(runner.control.call_slots().active, 0);
    }
    Ok(())
}

#[tokio::test]
async fn shutdown_cancels_all_prepared_calls_without_another_turn() -> Result<(), ControlError> {
    let mut runner = office()?;
    let account = desk()?;
    let request = from_101("102");
    let mut pending = Vec::new();
    for label in ["first", "second", "first"] {
        let id = CallId::try_from(label.to_owned())?;
        let super::CallPreparation::Reserve(_, permit) =
            runner.prepare_call(account.clone(), id, request.clone())?
        else {
            return Err(ControlError::Invalid("Unexpected call result"));
        };
        assert!(!permit.is_closed());
        pending.push(permit);
    }
    runner.close().await?;
    assert!(pending.iter().all(tokio::sync::watch::Receiver::is_closed));
    assert!(runner.apps.preparing.is_empty());
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[test]
fn cancelling_one_of_a_full_set_of_preparations_only_releases_its_slot() -> Result<(), ControlError>
{
    let mut runner = office()?;
    let account = desk()?;
    let request = from_101("102");
    let limit = runner.requests.max_capacity();
    let id = |n| CallId::try_from(format!("pending-{n}"));
    let mut permits = Vec::new();
    for n in 0..limit {
        let super::CallPreparation::Reserve(_, permit) =
            runner.prepare_call(account.clone(), id(n)?, request.clone())?
        else {
            return Err(ControlError::Invalid("Expected a pending call"));
        };
        permits.push(permit);
    }
    let middle = limit / 2;
    let retry = runner.prepare_call(account.clone(), id(middle)?, request.clone())?;
    assert!(matches!(
        runner.prepare_call(account.clone(), id(limit)?, request.clone()),
        Err(ControlError::Capacity)
    ));
    runner.end_app_call(&account, id(middle)?, 1)?;
    let replacement = runner.prepare_call(account, id(limit)?, request)?;
    for (n, permit) in permits.iter().enumerate() {
        assert_eq!(permit.is_closed(), n == middle);
    }
    assert!(matches!(retry, super::CallPreparation::Reserve(_, permit)
        if permit.is_closed()));
    assert!(
        matches!(replacement, super::CallPreparation::Reserve(_, permit)
        if !permit.is_closed())
    );
    assert_eq!(runner.apps.preparing.len(), limit);
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[test]
fn the_last_abandoned_attempt_releases_its_preparation_on_the_next_turn() -> Result<(), ControlError>
{
    let mut runner = office()?;
    let account = desk()?;
    let id = CallId::try_from("abandoned".to_owned())?;
    let request = from_101("102");
    let first = runner.prepare_call(account.clone(), id.clone(), request.clone())?;
    let retry = runner.prepare_call(account, id, request)?;
    assert_eq!(runner.apps.preparing.len(), 1);
    drop(first);
    runner.settle(1)?;
    assert_eq!(runner.apps.preparing.len(), 1);
    drop(retry);
    runner.settle(2)?;
    assert!(runner.apps.preparing.is_empty());
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[tokio::test]
async fn hangup_before_dispatch_cancels_a_call_already_reserved_in_storage(
) -> Result<(), ControlError> {
    use crate::runner::number_tests::OFFICE;
    use futures_util::FutureExt;
    let directory =
        tempfile::tempdir().map_err(|error| ControlError::Adapter(error.to_string()))?;
    let (port, worker) = crate::storage::StorageWorker::start(directory.path().to_owned())
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?;
    let config =
        rusterisk_config::Config::from_toml(OFFICE).map_err(ControlError::Configuration)?;
    let (controller, runner, _effects) = crate::Controller::new(config, 2);
    let mut runner = runner.with_storage(port.clone())?.compose();
    let id = CallId::try_from("cancel-before-dial".to_owned())?;
    let request = from_101("102");
    let call = controller.request_call(desk()?, id.clone(), CallCommand::Originate(request));
    tokio::pin!(call);
    assert!(call.as_mut().now_or_never().is_none());
    let prepare = runner
        .requests
        .try_recv()
        .map_err(|_| ControlError::Invalid("Missing call preparation"))?;
    runner.request(prepare, 0)?;
    let hangup = controller.end_call(desk()?, id.clone());
    tokio::pin!(hangup);
    assert!(hangup.as_mut().now_or_never().is_none());
    let cancel = runner
        .requests
        .try_recv()
        .map_err(|_| ControlError::Invalid("Missing hangup"))?;
    let dispatch = tokio::select! {
        _ = call.as_mut() => return Err(ControlError::Invalid("Call completed before dispatch")),
        message = runner.requests.recv() => message.ok_or(ControlError::ServiceClosed)?,
    };
    let extra_wake = runner.closed.try_recv();
    runner.request(cancel, 1)?;
    hangup.await?;
    runner.request(dispatch, 2)?;
    let result = call.await;
    let invitations = starts(&mut runner);
    let active = runner.control.call_slots().active;
    let reusable = port.reserve_call("reception".to_owned(), id).await;
    runner.close().await?;
    worker
        .close()
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?;
    assert!(!reusable.map_err(|error| ControlError::Adapter(error.to_string()))?);
    assert_eq!(
        extra_wake,
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    );
    assert_eq!(invitations.len(), 0, "A cancelled request rang the phone");
    assert_eq!(active, 0);
    assert!(
        matches!(result, Err(ControlError::Conflict(_))),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn deleting_a_deferred_call_prevents_a_late_retry_from_ringing() -> Result<(), ControlError> {
    let mut runner = office()?;
    let account = desk()?;
    let id = CallId::try_from("deferred".to_owned())?;
    let request = from_101("102");
    runner.apps.remember(
        &account.username,
        SavedOrigin::Deferred {
            id: id.clone(),
            request: request.clone(),
        },
    );
    for _ in 0..2 {
        runner.end_app_call(&account, id.clone(), 2)?;
    }
    let super::CallPreparation::Reserve(_, permit) =
        runner.prepare_call(account.clone(), id.clone(), request.clone())?
    else {
        return Err(ControlError::Invalid("Unexpected call result"));
    };
    let retry = CallCommand::Reserved {
        request,
        reservation: super::OriginReservation::Existing,
        permit,
    };
    let delayed = runner.app_call(&account, id, retry, 3);
    assert!(
        matches!(delayed, Err(ControlError::Conflict(_))),
        "{delayed:?}"
    );
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn conflicting_calls_stop_before_any_storage_request() -> Result<(), ControlError> {
    let mut runner = office()?;
    let account = desk()?;
    let id = CallId::try_from("one-call".to_owned())?;
    let initial = from_101("102");
    let other = from_101("103");
    runner.app_call(&account, id.clone(), CallCommand::Originate(initial), 0)?;
    assert_eq!(starts(&mut runner).len(), 1);
    for turn in 1..=2 {
        assert!(matches!(
            runner.prepare_call(account.clone(), id.clone(), other.clone()),
            Err(ControlError::Conflict(_))
        ));
        runner.end_app_call(&account, id.clone(), turn)?;
    }
    assert!(starts(&mut runner).is_empty());
    Ok(())
}

#[test]
fn evicting_a_pending_reservation_disallows_retry_even_with_the_same_body(
) -> Result<(), ControlError> {
    use super::{Applications, OriginAction, OriginReservation, REPLAY_LIMIT};
    let mut apps = Applications::default();
    let request = from_101("102");
    let key = (
        "reception".to_owned(),
        CallId::try_from("waiting".to_owned())?,
    );
    let same_id = ("office".to_owned(), key.1.clone());
    for name in [&key.0, &same_id.0] {
        apps.remember(
            name,
            SavedOrigin::Deferred {
                id: key.1.clone(),
                request: request.clone(),
            },
        );
    }
    for index in 1..REPLAY_LIMIT {
        apps.remember(
            &key.0,
            SavedOrigin::Deferred {
                id: CallId::try_from(format!("reservation-{index}"))?,
                request: request.clone(),
            },
        );
    }
    assert_eq!(apps.saved.len(), REPLAY_LIMIT);
    assert_eq!(
        apps.origin_action(&key, &request, OriginReservation::Existing),
        OriginAction::Conflict
    );
    apps.forget_deferred(&key);
    assert_eq!(
        apps.origin_action(&same_id, &request, OriginReservation::Existing),
        OriginAction::Dial
    );
    apps.forget_deferred(&same_id);
    assert_eq!(
        apps.origin_action(&same_id, &request, OriginReservation::Existing),
        OriginAction::Conflict
    );
    Ok(())
}

#[tokio::test]
async fn replaying_a_live_or_finished_call_needs_one_turn() -> Result<(), ControlError> {
    use crate::runner::number_tests::OFFICE;
    use futures_util::FutureExt;
    let config =
        rusterisk_config::Config::from_toml(OFFICE).map_err(ControlError::Configuration)?;
    let (controller, runner, _effects) = crate::Controller::new(config, 4);
    let mut runner = runner.compose();
    let account = desk()?;
    let id = CallId::try_from("cached".to_owned())?;
    let request = from_101("102");
    runner.app_call(
        &account,
        id.clone(),
        CallCommand::Originate(request.clone()),
        0,
    )?;
    assert_eq!(starts(&mut runner).len(), 1);
    for expected in [CallState::Calling, CallState::Ended] {
        let retry =
            controller.request_call(desk()?, id.clone(), CallCommand::Originate(request.clone()));
        tokio::pin!(retry);
        assert!(retry.as_mut().now_or_never().is_none());
        let message = runner
            .requests
            .try_recv()
            .map_err(|_| ControlError::Invalid("Missing call request"))?;
        runner.request(message, 1)?;
        let call = retry
            .as_mut()
            .now_or_never()
            .ok_or(ControlError::Invalid("Replay needed another turn"))??;
        assert_eq!(call.state, expected);
        assert!(runner.requests.is_empty());
        assert!(starts(&mut runner).is_empty());
        runner.end_app_call(&account, id.clone(), 2)?;
    }
    runner.close().await
}

#[tokio::test]
async fn losing_the_request_queue_before_storage_preserves_the_call_id() -> Result<(), ControlError>
{
    use crate::runner::number_tests::OFFICE;
    use futures_util::FutureExt;
    let directory =
        tempfile::tempdir().map_err(|error| ControlError::Adapter(error.to_string()))?;
    let (port, worker) = crate::storage::StorageWorker::start(directory.path().to_owned())
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?;
    let config =
        rusterisk_config::Config::from_toml(OFFICE).map_err(ControlError::Configuration)?;
    let (controller, runner, _effects) = crate::Controller::new(config, 2);
    let mut runner = runner.with_storage(port.clone())?.compose();
    let id = CallId::try_from("queue".to_owned())?;
    let request = from_101("102");
    let call = controller.request_call(desk()?, id.clone(), CallCommand::Originate(request));
    tokio::pin!(call);
    assert!(call.as_mut().now_or_never().is_none());
    let message = runner
        .requests
        .try_recv()
        .map_err(|_| ControlError::Invalid("Missing call request"))?;
    runner.request(message, 0)?;
    let slots = controller
        .requests
        .try_reserve_many(controller.requests.max_capacity())
        .map_err(ControlError::queue)?;
    let refused = call.await;
    drop(slots);
    let woke = runner.closed.try_recv();
    runner.settle(1)?;
    let released = runner.apps.preparing.is_empty();
    let available = port.reserve_call("reception".to_owned(), id).await;
    runner.close().await?;
    worker
        .close()
        .await
        .map_err(|error| ControlError::Adapter(error.to_string()))?;
    assert!(matches!(refused, Err(ControlError::Capacity)));
    assert!(woke.is_ok(), "No wake for the abandoned preparation");
    assert!(released);
    assert!(
        available.map_err(|error| ControlError::Adapter(error.to_string()))?,
        "An undeliverable request consumed the call ID"
    );
    assert!(starts(&mut runner).is_empty());
    Ok(())
}
