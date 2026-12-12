use rusterisk_api::calls::{CallId, CallRequest, CallState};
use rusterisk_client::{Client, Error};
use rusterisk_server::{test_time::Wait, Controller};
use std::{io, time::Duration};
use tokio::net::TcpListener;

const SETTINGS: &str = r#"
[extensions.101]
password = "alice-pass"
[extensions.102]
password = "bob-pass"
[applications.desk]
password = "desk-pass"
originate_from = ["101"]
destinations = ["102"]
[[routes]]
number = "700"
from = ["101"]
destination = "101"
application = "desk"
"#;

async fn with_server<F, Fut>(test: F) -> io::Result<()>
where
    F: FnOnce(Client, Controller) -> Fut,
    Fut: std::future::Future<Output = io::Result<()>>,
{
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let client = Client::new(
        &format!("http://{}", listener.local_addr()?),
        "desk",
        "desk-pass",
    )
    .map_err(io::Error::other)?;
    let config = rusterisk_config::Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    let (controller, runner, _effects) = Controller::new(config, 8);
    let running = tokio::spawn(runner.run());
    let router = rusterisk_server::http::router(controller.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                if stopped.await.is_err() {
                    tracing::debug!("Test ended before shutdown");
                }
            })
            .await
    });
    let result = test(client, controller.clone()).await;
    controller.shutdown();
    stop.send(())
        .map_err(|()| io::Error::other("HTTP server stopped early"))?;
    Wait::Shutdown
        .bounded(server)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)??;
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    result
}

#[tokio::test]
async fn a_typed_client_starts_reads_and_ends_one_call_by_id() -> io::Result<()> {
    with_server(|client, _| async move {
        let id = CallId::try_from("visit_42".to_owned()).map_err(io::Error::other)?;
        let request = CallRequest {
            from: "101".into(),
            number: "102".into(),
        };
        let call = client
            .originate(&id, &request)
            .await
            .map_err(io::Error::other)?;
        assert_eq!(call.id, id);
        assert_eq!(call.state, CallState::Calling);
        assert_eq!(client.call(&id).await.map_err(io::Error::other)?, call);
        let digits = rusterisk_api::calls::MediaRequest::SendDigits {
            side: rusterisk_api::calls::CallSide::Destination,
            digits: "7#".into(),
        };
        assert!(matches!(
            client.call_media(&id, &digits).await,
            Err(Error::Api { status: 403, .. })
        ));
        client.end_call(&id).await.map_err(io::Error::other)?;
        assert!(matches!(
            client.call(&id).await,
            Err(Error::Api { status: 404, .. })
        ));
        Ok(())
    })
    .await
}

async fn next(
    events: &mut rusterisk_client::CallEvents,
) -> io::Result<Option<rusterisk_api::calls::CallEvent>> {
    Wait::Ready
        .bounded(events.next())
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)
}

#[tokio::test]
async fn the_client_reads_a_snapshot_and_the_next_incoming_call() -> io::Result<()> {
    use rusterisk_api::calls::CallEvent;
    with_server(|client, controller| async move {
        let mut events = client.events().await.map_err(io::Error::other)?;
        assert!(matches!(next(&mut events).await?, Some(CallEvent::Snapshot { calls }) if calls.is_empty()));
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(12)).await;
        tokio::time::resume();
        controller.incoming(rusterisk_server::IncomingCall {
            id: "dialog".to_owned().try_into().map_err(io::Error::other)?,
            endpoint: "101".into(),
            caller: "display".into(),
            context: "101".into(),
            extension: "700".into(),
            target: rusterisk_server::IncomingTarget::Dialplan,
        }).await.map_err(io::Error::other)?;
        let Some(CallEvent::Incoming { call }) = next(&mut events).await? else {
            return Err(io::Error::other("Expected incoming call"));
        };
        assert_eq!(call.number, "700");
        assert_eq!(call.state, CallState::AwaitingDestination);
        let choice = rusterisk_api::calls::ChooseDestination { destination: "102".into() };
        let ringing = client.choose_destination(&call.id, &choice).await.map_err(io::Error::other)?;
        assert_eq!(ringing.state, CallState::Ringing);
        assert_eq!(ringing.destination.as_deref(), Some("102"));
        assert_eq!(next(&mut events).await?, Some(CallEvent::Updated { call: ringing }));
        client.end_call(&call.id).await.map_err(io::Error::other)?;
        assert!(matches!(next(&mut events).await?, Some(CallEvent::Updated { call: ended }) if ended.id == call.id && ended.state == CallState::Ended));
        Ok(())
    }).await
}

#[tokio::test]
async fn a_client_can_check_the_call_contract_version_before_placing_a_call() -> io::Result<()> {
    with_server(|client, _| async move {
        assert_eq!(
            client.call_api_version().await.map_err(io::Error::other)?,
            env!("CARGO_PKG_VERSION")
        );
        Ok(())
    })
    .await
}
