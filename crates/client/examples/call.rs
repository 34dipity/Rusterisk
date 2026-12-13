use rusterisk_client::{
    api::calls::{CallEvent, CallId, CallRequest, CallState},
    Client, Error,
};
use std::{future::Future, time::Duration};

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<(), Error> {
    let client = Client::new(
        &setting("RUSTERISK_URL", Some("http://127.0.0.1:8088"))?,
        &setting("RUSTERISK_APP", Some("calls"))?,
        &setting("RUSTERISK_PASSWORD", None)?,
    )?;
    let id = CallId::try_from(uuid::Uuid::new_v4().to_string())?;
    let options = CallRequest {
        from: setting("RUSTERISK_FROM", Some("101"))?,
        number: setting("RUSTERISK_NUMBER", Some("102"))?,
    };
    run_call(client, id, options, async {
        tokio::signal::ctrl_c().await.map_err(Error::from)
    })
    .await
}

fn setting(name: &'static str, default: Option<&str>) -> Result<String, Error> {
    match std::env::var(name) {
        Ok(value) => Ok(value),
        Err(std::env::VarError::NotPresent) => default.map(String::from).ok_or(Error::Invalid(
            "set RUSTERISK_PASSWORD before starting the example",
        )),
        Err(std::env::VarError::NotUnicode(_)) => {
            Err(Error::Invalid("environment values must use Unicode"))
        }
    }
}

async fn run_call(
    client: Client,
    id: CallId,
    options: CallRequest,
    stop: impl Future<Output = Result<(), Error>>,
) -> Result<(), Error> {
    let mut events = client.events().await?;
    let accepted = client.originate(&id, &options).await;
    if let Err(Error::Api { status: 409, .. }) = accepted {
        return accepted.map(|_| ());
    }
    let result = async {
        let call = accepted?;
        println!("{} {:?}", id.as_str(), call.state);
        if call.state == CallState::Ended {
            return Ok(());
        }
        let conversation = async {
            while let Some(event) = events.next().await? {
                if let CallEvent::Updated { call } = event {
                    if call.id == id {
                        println!("{} {:?}",id.as_str(),call.state);
                        if call.state == CallState::Ended { return Ok(()); }
                    }
                }
            }
            Err(Error::Closed)
        };
        tokio::select! {
            stopped = stop => stopped,
            completed = tokio::time::timeout(Duration::from_secs(3600), conversation) => completed.map_err(|_|Error::Timeout)?,
        }
    }.await;
    let cleanup = client.end_call(&id).await;
    if let Err(error) = &cleanup {
        eprintln!("Ending the call failed with {error}");
    }
    result.and(cleanup)
}

#[cfg(test)]
mod tests {
    use rusterisk_client::{api::calls::CallRequest, Client, Error};
    use std::future::IntoFuture;

    #[tokio::test]
    async fn stopping_the_example_during_call_setup_releases_the_remote_channel(
    ) -> Result<(), Error> {
        let config = rusterisk_config::Config::from_toml(
            r#"
[extensions.101]
password = "alice"
[extensions.102]
password = "bob"
[applications.app]
password = "test-password"
originate_from = ["101"]
destinations = ["102"]
"#,
        )
        .map_err(|_| Error::Invalid("test configuration"))?;
        let (controller, runner, mut effects) = rusterisk_server::Controller::new(config, 4);
        let runner = tokio::spawn(runner.run());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let server = tokio::spawn(
            axum::serve(listener, rusterisk_server::http::router(controller.clone())).into_future(),
        );
        let client = Client::new(&format!("http://{address}"), "app", "test-password")?;
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let result = async {
            let demo = tokio::spawn(super::run_call(
                client.clone(),
                "example".to_owned().try_into()?,
                CallRequest {
                    from: "101".into(),
                    number: "102".into(),
                },
                async { stopped.await.map_err(|_| Error::Closed) },
            ));
            let effect = rusterisk_server::test_time::Wait::Ready
                .bounded(effects.recv())
                .await
                .map_err(|_| Error::Timeout)?
                .ok_or(Error::Closed)?;
            let rusterisk_server::Effect::Start { key, .. } = effect else {
                return Err(Error::Invalid("expected start effect"));
            };
            stop.send(()).map_err(|_| Error::Closed)?;
            rusterisk_server::test_time::Wait::Ready
                .bounded(demo)
                .await
                .map_err(|_| Error::Timeout)?
                .map_err(|_| Error::Closed)??;
            let effect = effects.recv().await.ok_or(Error::Closed)?;
            assert!(
                matches!(effect, rusterisk_server::Effect::Release { key: ended } if ended == key)
            );
            let id = "example".to_owned().try_into()?;
            assert!(matches!(
                client.call(&id).await,
                Err(Error::Api { status: 404, .. })
            ));
            assert!(effects.try_recv().is_err());
            Ok(())
        }
        .await;
        controller.shutdown();
        runner
            .await
            .map_err(|_| Error::Closed)?
            .map_err(|_| Error::Closed)?;
        server.abort();
        assert!(server.await.is_err());
        result
    }
}
