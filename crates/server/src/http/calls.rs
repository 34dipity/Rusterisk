use crate::{runner::CallCommand, ControlError, Controller, Credentials};
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Path, State},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use rusterisk_api::calls::{CallOperation, CallRequest, ChooseDestination};
use std::collections::BTreeMap;

pub(super) fn router(controller: Controller) -> Router {
    Router::new()
        .route(
            "/openapi.json",
            get(|| async { Json(rusterisk_api::calls::openapi()) }),
        )
        .route(
            CallOperation::Get.path(),
            get(get_call).put(originate).delete(end_call),
        )
        .route(CallOperation::Media.path(), post(call_media))
        .route(CallOperation::Choose.path(), put(choose_destination))
        .route(
            CallOperation::Events.path(),
            get(events).head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .layer(DefaultBodyLimit::max(16384))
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

async fn originate(
    State(controller): State<Controller>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    Json(request): Json<CallRequest>,
) -> Response {
    execute(
        controller,
        id,
        uri,
        headers,
        CallCommand::Originate(request),
    )
    .await
}

async fn call_media(
    State(controller): State<Controller>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    Json(request): Json<rusterisk_api::calls::MediaRequest>,
) -> Response {
    let result = async {
        let credentials = login(&headers, &uri)?;
        controller
            .call_media(credentials, id.try_into()?, request)
            .await
    }
    .await;
    match result {
        Ok(()) => StatusCode::ACCEPTED.into_response(),
        Err(error) => super::error(error),
    }
}

async fn end_call(
    State(controller): State<Controller>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let result = async {
        let credentials = login(&headers, &uri)?;
        controller.end_call(credentials, id.try_into()?).await
    }
    .await;
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => super::error(error),
    }
}

async fn get_call(
    State(controller): State<Controller>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    execute(controller, id, uri, headers, CallCommand::Get).await
}

async fn choose_destination(
    State(controller): State<Controller>,
    Path(id): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    Json(choice): Json<ChooseDestination>,
) -> Response {
    execute(
        controller,
        id,
        uri,
        headers,
        CallCommand::Choose(choice.destination),
    )
    .await
}

async fn execute(
    controller: Controller,
    id: String,
    uri: Uri,
    headers: HeaderMap,
    command: CallCommand,
) -> Response {
    let result = async {
        let credentials = login(&headers, &uri)?;
        controller
            .request_call(credentials, id.try_into()?, command)
            .await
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
