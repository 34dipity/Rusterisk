use super::SETTINGS;
use rusterisk_config::Config;
use rusterisk_server::{listener::HttpServer, Controller, Effect};
use rusterisk_test_support::Wait;
use std::{io, path::Path, process::Stdio};

#[tokio::test]
async fn a_node_client_reconnects_and_retries_without_another_phone_call() -> io::Result<()> {
    let mut config = Config::from_toml(SETTINGS).map_err(io::Error::other)?;
    config.http.bind.set_port(0);
    let (controller, runner, mut effects) = Controller::new(config.clone(), 8);
    let http = HttpServer::bind(&config.http, controller.clone())
        .await
        .map_err(io::Error::other)?;
    let address = http.local_addr().map_err(io::Error::other)?;
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/interop/node-ari-client/scenario.ts");
    let mut child = tokio::process::Command::new("node")
        .arg("--max-old-space-size=128")
        .arg(script)
        .env("RUSTERISK_ACTUAL_URL", format!("http://{address}"))
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let drive = async {
        let status = Wait::Scenario.bounded(child.wait()).await;
        controller.shutdown();
        match status {
            Ok(result) => result,
            Err(error) => {
                child.kill().await?;
                Err(io::Error::other(error))
            }
        }
    };
    let (status, control, listener) = Wait::Shutdown
        .bounded(async { tokio::join!(drive, runner.run(), http.run()) })
        .await
        .map_err(io::Error::other)?;
    control.map_err(io::Error::other)?;
    listener.map_err(io::Error::other)?;
    assert!(status?.success());
    let Ok(Effect::Start { key, endpoint, .. }) = effects.try_recv() else {
        return Err(io::Error::other("Missing source phone"));
    };
    assert!(endpoint.ends_with("101"));
    assert!(matches!(effects.try_recv(), Ok(Effect::Release { key: ended }) if ended == key));
    assert!(effects.is_empty());
    Ok(())
}
