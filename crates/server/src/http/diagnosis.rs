use super::{credentials, error, id};
use crate::{runner::DiagnosisTarget, ControlError, Controller};
use axum::{
    extract::{Path, State},
    http::{header, HeaderMap},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use rusterisk_api::ManagementOperation;

pub(super) fn router(controller: Controller) -> Router {
    Router::new()
        .route(
            ManagementOperation::Capabilities.metadata().path,
            get(capabilities),
        )
        .route(
            ManagementOperation::DiagnoseExtension.metadata().path,
            get(number),
        )
        .route(
            ManagementOperation::ListEndpoints.metadata().path,
            get(endpoints),
        )
        .route(
            ManagementOperation::DiagnoseEndpoint.metadata().path,
            get(endpoint),
        )
        .route(
            ManagementOperation::ListChannels.metadata().path,
            get(channels),
        )
        .route(
            ManagementOperation::DiagnoseChannel.metadata().path,
            get(channel),
        )
        .route(
            ManagementOperation::DiagnoseRuntime.metadata().path,
            get(runtime),
        )
        .with_state(controller)
}

async fn capabilities(State(controller): State<Controller>, headers: HeaderMap) -> Response {
    read(controller, &headers, Ok(DiagnosisTarget::Capabilities)).await
}

async fn runtime(State(controller): State<Controller>, headers: HeaderMap) -> Response {
    read(controller, &headers, Ok(DiagnosisTarget::Runtime)).await
}

async fn number(
    State(controller): State<Controller>,
    Path((from, number)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let target = if [&from, &number].iter().any(|s| {
        s.is_empty() || s.len() > 256 || s.contains('/') || s.chars().any(char::is_control)
    }) {
        Err(ControlError::Invalid("Invalid source or number"))
    } else {
        Ok(DiagnosisTarget::Extension { from, number })
    };
    read(controller, &headers, target).await
}

async fn endpoints(State(controller): State<Controller>, headers: HeaderMap) -> Response {
    read(controller, &headers, Ok(DiagnosisTarget::Endpoints)).await
}

async fn endpoint(
    State(controller): State<Controller>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    read(
        controller,
        &headers,
        id(&name).map(DiagnosisTarget::Endpoint),
    )
    .await
}

async fn channels(State(controller): State<Controller>, headers: HeaderMap) -> Response {
    read(controller, &headers, Ok(DiagnosisTarget::Channels)).await
}

async fn channel(
    State(controller): State<Controller>,
    Path(channel): Path<String>,
    headers: HeaderMap,
) -> Response {
    read(
        controller,
        &headers,
        id(&channel).map(DiagnosisTarget::Channel),
    )
    .await
}

async fn read(
    controller: Controller,
    headers: &HeaderMap,
    target: Result<DiagnosisTarget, ControlError>,
) -> Response {
    let result = async {
        let auth = credentials(headers)?;
        let origin = headers
            .get(header::ORIGIN)
            .map(|value| value.to_str().map(str::to_owned))
            .transpose()
            .map_err(|_| ControlError::Forbidden)?;
        let target = target?;
        if matches!(target, DiagnosisTarget::Runtime) {
            let mut report = controller
                .diagnose(auth.clone(), origin.clone(), target)
                .await?;
            match controller
                .stored_recording(auth, origin, crate::StoredRecordingOperation::Storage)
                .await
            {
                Ok(crate::StoredRecordingResponse::Storage(storage)) => {
                    report["storage"] = serde_json::to_value(storage)?;
                }
                Err(ControlError::Unsupported) => {}
                Err(error) => return Err(error),
                Ok(
                    crate::StoredRecordingResponse::History(_)
                    | crate::StoredRecordingResponse::Released
                    | crate::StoredRecordingResponse::File(_),
                ) => return Err(ControlError::Encoding("Invalid storage observation".into())),
            }
            Ok(report)
        } else {
            controller.diagnose(auth, origin, target).await
        }
    }
    .await;
    match result {
        Ok(value) => Json(value).into_response(),
        Err(problem) => error(problem),
    }
}
