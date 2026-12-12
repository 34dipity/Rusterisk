use rusterisk_api::calls::{CallId, CallRequest, CallState};
use rusterisk_client::{Client, Error};
use rusterisk_server::Controller;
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
    let result =
        tokio::time::timeout(Duration::from_secs(8), test(client, controller.clone())).await;
    controller.shutdown();
    stop.send(())
        .map_err(|()| io::Error::other("HTTP server stopped early"))?;
    server.await.map_err(io::Error::other)??;
    running
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    result.map_err(io::Error::other)?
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
        client.end_call(&id).await.map_err(io::Error::other)?;
        assert!(matches!(
            client.call(&id).await,
            Err(Error::Api { status: 404, .. })
        ));
        Ok(())
    })
    .await
}
