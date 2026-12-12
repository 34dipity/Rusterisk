use crate::{ControlError, Controller, Credentials, Outcome};
use axum::{
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use base64::Engine;
use rusterisk_api::ChannelId;
use std::collections::BTreeMap;
mod calls;
mod configuration;
mod diagnosis;
mod observation;
mod rtp_observation;
mod storage;
mod test_call;

pub fn router(controller: Controller) -> Router {
    with_management(Router::new(), controller, None)
}

pub fn router_with_media(controller: Controller, media: crate::media::MediaPort) -> Router {
    with_management(
        media_router(controller.clone(), media.clone()),
        controller,
        Some(media),
    )
}

pub(crate) fn with_management(
    application: Router,
    controller: Controller,
    media: Option<crate::media::MediaPort>,
) -> Router {
    application
        .merge(calls::router(controller.clone()))
        .merge(storage::router(controller.clone()))
        .merge(configuration::router(controller.clone()))
        .merge(observation::router(controller.clone()))
        .merge(diagnosis::router(controller.clone()))
        .merge(test_call::router(controller.clone(), media.clone()))
        .merge(rtp_observation::router(controller, media))
}

pub(crate) fn media_router(controller: Controller, media: crate::media::MediaPort) -> Router {
    Router::new().route(
        "/media/{connection_id}",
        get(
            move |uri: Uri,
                  headers: HeaderMap,
                  upgrade: Result<
                axum::extract::ws::WebSocketUpgrade,
                axum::extract::ws::rejection::WebSocketUpgradeRejection,
            >| {
                crate::media_websocket::upgrade(
                    controller.clone(),
                    media.clone(),
                    uri,
                    headers,
                    upgrade,
                )
            },
        ),
    )
}

#[derive(Clone, Copy)]
pub(crate) enum HttpScheme {
    Http,
    Https,
}

pub(crate) fn error(error: ControlError) -> Response {
    let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = (
        status,
        Json(rusterisk_api::ApiError {
            message: error.to_string(),
        }),
    )
        .into_response();
    if status == StatusCode::UNAUTHORIZED {
        response.headers_mut().insert(
            "WWW-Authenticate",
            axum::http::HeaderValue::from_static("Basic realm=\"Rusterisk\""),
        );
    }
    response
}

pub(crate) fn credentials(
    headers: &HeaderMap,
    parameters: &BTreeMap<String, String>,
) -> Result<Credentials, ControlError> {
    let text = if let Some(header) = headers.get("Authorization") {
        let value = header.to_str().map_err(|_| ControlError::Unauthorized)?;
        if value.len() > 1024 {
            return Err(ControlError::Unauthorized);
        }
        let encoded = value
            .strip_prefix("Basic ")
            .ok_or(ControlError::Unauthorized)?;
        String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|_| ControlError::Unauthorized)?,
        )
        .map_err(|_| ControlError::Unauthorized)?
    } else {
        parameters
            .get("api_key")
            .cloned()
            .ok_or(ControlError::Unauthorized)?
    };
    let (username, password) = text.split_once(':').ok_or(ControlError::Unauthorized)?;
    Credentials::new(username.into(), password.into())
}

pub(crate) fn parameters(uri: &Uri) -> Result<BTreeMap<String, String>, ControlError> {
    if uri.to_string().len() > 4096 {
        return Err(ControlError::Invalid("Request URI too long"));
    }
    let pairs: Vec<(String, String)> = serde_urlencoded::from_str(uri.query().unwrap_or(""))
        .map_err(|_| ControlError::Invalid("Invalid query parameters"))?;
    if pairs.len() > 32 {
        return Err(ControlError::Invalid("Too many query parameters"));
    }
    let mut parameters = BTreeMap::new();
    for (key, value) in pairs {
        if parameters.insert(key, value).is_some() {
            return Err(ControlError::Invalid("Duplicate query parameter"));
        }
    }
    Ok(parameters)
}

fn id(value: &str) -> Result<ChannelId, ControlError> {
    Ok(ChannelId::try_from(value.to_owned())?)
}
fn response(outcome: Outcome) -> Result<Response, ControlError> {
    let status = StatusCode::from_u16(outcome.status)
        .map_err(|error| ControlError::Encoding(error.to_string()))?;
    let mut response = match outcome.body {
        Some(body) => (status, Json(body)).into_response(),
        None => status.into_response(),
    };
    if let Some(location) = outcome.location {
        response.headers_mut().insert(
            axum::http::header::LOCATION,
            location
                .parse()
                .map_err(|error: axum::http::header::InvalidHeaderValue| {
                    ControlError::Encoding(error.to_string())
                })?,
        );
    }
    Ok(response)
}
