use super::{CallCommand, SavedOrigin};
use crate::runner::{
    app_tests::desk,
    number_tests::{office, starts},
};
use crate::ControlError;
use rusterisk_api::calls::{CallId, CallRequest};

#[test]
fn deleting_a_deferred_call_prevents_a_late_retry_from_ringing() -> Result<(), ControlError> {
    let mut runner = office()?;
    let account = desk()?;
    let id = CallId::try_from("deferred".to_owned())?;
    let request = CallRequest {
        from: "101".into(),
        number: "102".into(),
    };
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
    let delayed = runner.app_call(&account, id, CallCommand::Replay(request), 3);
    assert!(
        matches!(delayed, Err(ControlError::Conflict(_))),
        "{delayed:?}"
    );
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.control.call_slots().active, 0);
    Ok(())
}
