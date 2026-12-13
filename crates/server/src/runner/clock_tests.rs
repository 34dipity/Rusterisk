use crate::{ControlError, Controller, Credentials, Effect};
use rusterisk_api::calls::{CallId, CallRequest};
use rusterisk_config::Config;
use std::time::Duration;
use tokio::time::Instant;

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

pub(super) fn configuration() -> Result<Config, ControlError> {
    Config::from_toml(
        r#"
[management]
username="reader"
password="reader-password"
[extensions.101]
password = "phone"
timeout = 1
[extensions.102]
password = "other"
[applications.app]
password = "test"
originate_from = ["101"]
destinations = ["102"]
media = true
[[routes]]
from = ["101"]
number = "200"
destination = "102"
application = "app"
"#,
    )
    .map_err(failure)
}

#[tokio::test(start_paused = true)]
async fn an_originated_channel_ends_at_its_timeout_on_virtual_time() -> Result<(), ControlError> {
    let (controller, runner, mut effects) = Controller::new(configuration()?, 4);
    let task = tokio::spawn(runner.run());
    let begun = Instant::now();
    controller
        .request_call(
            Credentials::new("app".into(), "test".into())?,
            CallId::try_from("timed".to_owned())?,
            super::CallCommand::Originate(CallRequest {
                from: "101".into(),
                number: "102".into(),
            }),
        )
        .await?;
    let Some(Effect::Start { key, .. }) = effects.recv().await else {
        return Err(ControlError::Invalid("Expected the call to start"));
    };
    let released = rusterisk_test_support::Wait::Ready
        .bounded(effects.recv())
        .await;
    let waited = begun.elapsed();
    controller.shutdown();
    task.await.map_err(failure)??;
    assert!(
        matches!(released, Ok(Some(Effect::Release { key: ended })) if ended == key),
        "the originate timeout released no call within five virtual seconds"
    );
    assert!(
        waited >= Duration::from_secs(1) && waited <= Duration::from_millis(1100),
        "the call ended after {waited:?} instead of at its one second timeout"
    );
    Ok(())
}
