use crate::ControlError;
use axum::{
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
    Router,
};
use rusterisk_config::Config;
use std::net::SocketAddr;
use uuid::Uuid;

const PAGE: &str = include_str!("../../../examples/browser/src/demo.html");
const STYLES: &str = concat!(
    include_str!("../../../examples/browser/style.css"),
    include_str!("../../../examples/browser/src/demo.css")
);
const SCRIPT: &str = include_str!("demo/phone.js");

pub(crate) struct Demo {
    first: Uuid,
    second: Uuid,
}

impl Demo {
    pub(crate) fn new() -> Result<(Config, Self), ControlError> {
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let config = Config::from_toml(&format!(
            r#"
http = "127.0.0.1:0"
[extensions.101]
password = "{first}"
webrtc = true
[extensions.102]
password = "{second}"
webrtc = true
"#
        ))
        .map_err(ControlError::Configuration)?;
        Ok((config, Self { first, second }))
    }

    pub(crate) fn router(self, address: SocketAddr) -> Router {
        Router::new()
            .route(
                "/",
                get(move |headers| async move { page(headers, address, "101", "102", self.first) }),
            )
            .route(
                "/102",
                get(
                    move |headers| async move { page(headers, address, "102", "101", self.second) },
                ),
            )
            .route(
                "/demo.css",
                get(|| async { ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], STYLES) }),
            )
            .route(
                "/demo.js",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                        SCRIPT,
                    )
                }),
            )
    }
}

fn page(
    headers: HeaderMap,
    address: SocketAddr,
    phone: &str,
    peer: &str,
    password: Uuid,
) -> Response {
    if headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        != Some(address.to_string().as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let body = PAGE
        .replace("{{phone}}", phone)
        .replace("{{peer}}", peer)
        .replace("{{password}}", &password.to_string());
    let policy = format!("default-src 'self'; connect-src ws://{address}; media-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'");
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, policy.as_str()),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Html(body),
    )
        .into_response()
}
