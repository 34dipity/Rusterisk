pub use api::calls::{
    CallEvent, CallId, CallRequest, CallSide, CallSnapshot, CallState, ChooseDestination,
    MediaRequest,
};
use base64::Engine;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION};
pub use rusterisk_api as api;
use serde::de::DeserializeOwned;
use std::time::Duration;

const MAX_RESPONSE: usize = 1024 * 1024;
mod calls;
pub use calls::CallEvents;
mod management;

#[derive(Debug)]
pub enum Error {
    Invalid(&'static str),
    Id(api::InvalidId),
    Io(std::io::Error),
    Transport(reqwest::Error),
    Json(serde_json::Error),
    Api { status: u16, message: api::ApiError },
    Capacity,
    Closed,
    Timeout,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) => f.write_str(message),
            Self::Id(error) => error.fmt(f),
            Self::Io(error) => error.fmt(f),
            Self::Transport(error) => error.fmt(f),
            Self::Json(error) => error.fmt(f),
            Self::Api { status, message } => write!(f, "HTTP {status}: {}", message.message),
            Self::Capacity => f.write_str("client capacity exceeded"),
            Self::Closed => f.write_str("client session closed"),
            Self::Timeout => f.write_str("client deadline expired"),
        }
    }
}
impl std::error::Error for Error {}
impl From<api::InvalidId> for Error {
    fn from(error: api::InvalidId) -> Self {
        Self::Id(error)
    }
}
impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Transport(error.without_url())
    }
}
impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: url::Url,
}

impl Client {
    pub fn new(address: &str, username: &str, password: &str) -> Result<Self, Error> {
        if address.len() > 2048 {
            return Err(Error::Invalid("server address exceeds 2048 bytes"));
        }
        let base =
            url::Url::parse(address).map_err(|_| Error::Invalid("invalid server address"))?;
        let loopback = match base.host() {
            Some(url::Host::Domain("localhost")) => true,
            Some(url::Host::Ipv4(address)) => address.is_loopback(),
            Some(url::Host::Ipv6(address)) => address.is_loopback(),
            Some(url::Host::Domain(_)) | None => false,
        };
        if !(base.scheme() == "https" || base.scheme() == "http" && loopback)
            || base.host().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.path() != "/"
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(Error::Invalid(
                "use an HTTPS origin or loopback HTTP origin",
            ));
        }
        if username.is_empty()
            || username.len() > 128
            || username.contains(':')
            || password.len() > 1024
        {
            return Err(Error::Invalid("invalid client credentials"));
        }
        let mut authorization = HeaderValue::from_str(&format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"))
        ))
        .map_err(|_| Error::Invalid("invalid client credentials"))?;
        authorization.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, authorization);
        let http = reqwest::Client::builder()
            .default_headers(headers)
            .connect_timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .pool_max_idle_per_host(4)
            .build()?;
        Ok(Self { http, base })
    }

    async fn decode_response<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, Error> {
        Self::decode_bounded(response, MAX_RESPONSE).await
    }

    async fn decode_bounded<T: DeserializeOwned>(
        mut response: reqwest::Response,
        limit: usize,
    ) -> Result<T, Error> {
        let status = response.status();
        let limit = if status.is_success() {
            limit
        } else {
            MAX_RESPONSE
        };
        if response
            .content_length()
            .is_some_and(|size| size > limit as u64)
        {
            return Err(Error::Capacity);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if chunk.len() > limit - body.len() {
                return Err(Error::Capacity);
            }
            body.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            return Err(Error::Api {
                status: status.as_u16(),
                message: serde_json::from_slice(&body)?,
            });
        }
        Ok(serde_json::from_slice(if body.is_empty() {
            b"null"
        } else {
            &body
        })?)
    }
}
