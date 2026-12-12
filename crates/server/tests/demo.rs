use rusterisk_server::runtime::Server;
use rusterisk_test_support::Wait;
use std::io;

async fn serve<F, Fut>(check: F) -> io::Result<()>
where
    F: FnOnce(std::net::SocketAddr) -> Fut,
    Fut: std::future::Future<Output = io::Result<()>>,
{
    let data = tempfile::tempdir()?;
    let server = Server::demo(data.path().to_owned())
        .await
        .map_err(io::Error::other)?;
    let address = server.local_addr().map_err(io::Error::other)?;
    assert!(address.ip().is_loopback());
    assert_ne!(address.port(), 0);
    assert_eq!(
        server.sip_listeners().map_err(io::Error::other)?,
        [("browser".to_string(), address)]
    );
    let control = server.controller();
    let running = tokio::spawn(server.run());
    let result = Wait::Scenario.bounded(check(address)).await;
    control.shutdown();
    Wait::Shutdown
        .bounded(running)
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    let _rebound = tokio::net::TcpListener::bind(address).await?;
    data.close()?;
    result.map_err(io::Error::other)?
}

fn password(page: &str) -> io::Result<&str> {
    page.split_once("data-password=\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(value, _)| value)
        .filter(|value| value.len() >= 32)
        .ok_or_else(|| io::Error::other("Missing phone password"))
}

#[tokio::test]
async fn the_local_demo_serves_two_temporary_accounts_and_offline_assets() -> io::Result<()> {
    serve(|address| async move {
        let client = reqwest::Client::new();
        let get = |path: &str| client.get(format!("http://{address}{path}")).send();
        let mut accounts = Vec::new();
        for (path, number, peer) in [("/", "101", "102"), ("/102", "102", "101")] {
            let response = get(path).await.map_err(io::Error::other)?;
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["cache-control"], "no-store");
            let page = response.text().await.map_err(io::Error::other)?;
            assert!(page.contains(&format!("Phone {number}")));
            assert!(page.contains(&format!("Call {peer}")));
            assert!(!page.contains("{{"));
            accounts.push(password(&page)?.to_owned());
        }
        assert_ne!(accounts[0], accounts[1]);
        for (path, expected) in [("/demo.js", "SIP.js"), ("/demo.css", "font-family")] {
            let response = get(path).await.map_err(io::Error::other)?;
            assert_eq!(response.status(), 200);
            let body = response.text().await.map_err(io::Error::other)?;
            assert!(body.contains(expected));
            assert!(accounts.iter().all(|password| !body.contains(password)));
        }
        let wrong_host = client
            .get(format!("http://{address}/"))
            .header("host", "example.org")
            .send()
            .await
            .map_err(io::Error::other)?;
        assert_eq!(wrong_host.status(), 403);
        Ok(())
    })
    .await
}
