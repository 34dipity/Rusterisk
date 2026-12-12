use crate::{ControlError, Controller, Credentials};
use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use std::collections::BTreeMap;

pub(super) fn router(controller: Controller) -> Router {
    Router::new()
        .route("/calls/{id}", get(get_call))
        .route(
            "/events",
            get(events).head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .with_state(controller)
}

fn login(headers: &HeaderMap, uri: &Uri) -> Result<Credentials, ControlError> {
    if uri.query().is_some() || headers.get_all(header::AUTHORIZATION).iter().count() != 1 {
        return Err(ControlError::Unauthorized);
    }
    if headers.contains_key(header::ORIGIN) {
        return Err(ControlError::Forbidden);
    }
    super::credentials(headers, &BTreeMap::new())
}

async fn get_call(
    State(controller): State<Controller>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let result = async {
        let credentials = login(&headers, &uri)?;
        controller.get_call(credentials, id.try_into()?).await
    }
    .await;
    match result {
        Ok(snapshot) => ([(header::CACHE_CONTROL, "no-store")], Json(snapshot)).into_response(),
        Err(error) => super::error(error),
    }
}

async fn events(State(controller): State<Controller>, uri: Uri, headers: HeaderMap) -> Response {
    let credentials = match login(&headers, &uri) {
        Ok(credentials) => credentials,
        Err(error) => return super::error(error),
    };
    let events = match controller.app_events(credentials).await {
        Ok(events) => events,
        Err(error) => return super::error(error),
    };
    let stream = futures_util::stream::unfold(events, |mut events| async move {
        let event = events.next().await?;
        let line = serde_json::to_vec(&event).map(|mut bytes| {
            bytes.push(b'\n');
            bytes
        });
        Some((line, events))
    });
    (
        [
            (header::CONTENT_TYPE, "application/x-ndjson"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Body::from_stream(stream),
    )
        .into_response()
}
