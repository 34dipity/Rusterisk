use rusterisk_client::{
    api::calls::{CallId, CallRequest, CallSide, MediaRequest},
    Client, Error,
};
use std::future::IntoFuture;

#[test]
fn client_settings_reject_credential_urls_and_insecure_external_management() {
    for address in [
        "ftp://localhost",
        "http://example.com",
        "http://127.0.0.1.evil.test",
        "https://user:secret@example.com",
        "https://example.com/ari",
        "https://example.com/?token=secret",
        "https://example.com/#fragment",
    ] {
        assert!(
            matches!(
                Client::new(address, "app", "password"),
                Err(Error::Invalid(_))
            ),
            "{address}"
        );
    }
}

#[tokio::test]
async fn request_limits_are_checked_before_connecting_to_the_server() -> Result<(), Error> {
    let client = Client::new("http://127.0.0.1:9", "app", "password")?;
    let id = CallId::try_from("later".to_owned())?;
    let request = CallRequest {
        from: "101".into(),
        number: "9".repeat(17000),
    };
    assert!(matches!(
        client.originate(&id, &request).await,
        Err(Error::Capacity)
    ));
    for digits in ["", "Z", "123456789012345678901234567890123"] {
        let request = MediaRequest::SendDigits {
            side: CallSide::Source,
            digits: digits.into(),
        };
        assert!(matches!(
            client.call_media(&id, &request).await,
            Err(Error::Invalid(_))
        ));
    }
    assert!(matches!(
        Client::new(
            &format!("https://{}.example", "a".repeat(2050)),
            "app",
            "password"
        ),
        Err(Error::Invalid(_))
    ));
    Ok(())
}

#[tokio::test]
async fn response_limits_apply_to_chunked_bodies_and_redirects_are_not_followed(
) -> Result<(), Error> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let app = axum::Router::new()
        .route(
            "/calls/later",
            axum::routing::get(|| async {
                axum::body::Body::from_stream(futures_util::stream::iter([
                    Ok::<_, std::io::Error>(vec![b' '; 600_000]),
                    Ok(vec![b' '; 600_000]),
                ]))
            }),
        )
        .route(
            "/openapi.json",
            axum::routing::get(|| async { axum::response::Redirect::temporary("/unexpected") }),
        )
        .route(
            "/unexpected",
            axum::routing::get(|| async { r#"{"info":{"version":"unexpected"}}"# }),
        );
    let server = tokio::spawn(axum::serve(listener, app).into_future());
    let result = async {
        let client = Client::new(&format!("http://{address}"), "app", "password")?;
        assert!(matches!(
            client.call(&CallId::try_from("later".to_owned())?).await,
            Err(Error::Capacity)
        ));
        assert!(client.call_api_version().await.is_err());
        Ok(())
    }
    .await;
    server.abort();
    assert!(server.await.is_err());
    result
}

#[test]
fn a_rejected_call_reports_the_native_http_status_and_message() {
    let rejected = Error::Api {
        status: 409,
        message: rusterisk_client::api::ApiError {
            message: "Call already ended".into(),
        },
    };
    assert_eq!(rejected.to_string(), "HTTP 409: Call already ended");
}
