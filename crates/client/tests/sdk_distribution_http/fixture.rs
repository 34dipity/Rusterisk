use axum::{
    body::Body,
    extract::{Query, State},
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
    Json, Router,
};
use rusterisk_client::{api, Client};
use rusterisk_server::test_time::Wait;
use std::{collections::BTreeMap, future::IntoFuture};
use tokio::sync::{mpsc, oneshot};

const ID: &str = "sdk-distribution-run";

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Mode {
    Successful,
    Preexisting,
    LostCreationResponse,
    MissingCall,
    SnapshotAndCleanupFailure,
    WrongVersion,
    RejectedCreation,
    CreationConflict,
    WrongCreatedResponse,
    DeleteIgnored,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Version,
    Inspect,
    Create,
    Snapshot,
    Delete,
}

pub struct Report {
    pub steps: Vec<Step>,
    pub exists: bool,
}

struct Request {
    step: Step,
    response: oneshot::Sender<Response>,
}

fn error(status: StatusCode) -> Response {
    (
        status,
        Json(api::ApiError {
            message: "fixture-password must remain absent from diagnostics".to_owned(),
        }),
    )
        .into_response()
}

async fn request(
    State(sender): State<mpsc::Sender<Request>>,
    Query(query): Query<BTreeMap<String, String>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        != Some("Basic YXBpOmZpeHR1cmUtcGFzc3dvcmQ=")
    {
        return error(StatusCode::UNAUTHORIZED);
    }
    let step = match (method, uri.path()) {
        (Method::GET, "/openapi.json") if query.is_empty() => Step::Version,
        (Method::GET, "/calls/sdk-distribution-run") if query.is_empty() => Step::Inspect,
        (Method::PUT, "/calls/sdk-distribution-run")
            if query.is_empty()
                && serde_json::from_slice::<api::calls::CallRequest>(&body)
                    .is_ok_and(|call| call.from == "101" && call.number == "102") =>
        {
            Step::Create
        }
        (Method::GET, "/events") if query.is_empty() => Step::Snapshot,
        (Method::DELETE, "/calls/sdk-distribution-run") if query.is_empty() => Step::Delete,
        _ => return error(StatusCode::BAD_REQUEST),
    };
    let (response, receiver) = oneshot::channel();
    if sender.send(Request { step, response }).await.is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE);
    }
    receiver
        .await
        .unwrap_or_else(|_| error(StatusCode::SERVICE_UNAVAILABLE))
}

fn call() -> Result<api::calls::CallSnapshot, std::io::Error> {
    Ok(api::calls::CallSnapshot {
        id: api::calls::CallId::try_from(ID.to_owned()).map_err(std::io::Error::other)?,
        from: "101".into(),
        caller: "101".into(),
        number: "102".into(),
        destination: None,
        state: api::calls::CallState::Calling,
    })
}

async fn respond(
    mut requests: mpsc::Receiver<Request>,
    mode: Mode,
) -> Result<Report, std::io::Error> {
    let call = call()?;
    let mut report = Report {
        steps: Vec::new(),
        exists: mode == Mode::Preexisting,
    };
    while let Some(request) = requests.recv().await {
        if report.steps.len() == 16 {
            return Err(std::io::Error::other("fixture request bound exceeded"));
        }
        report.steps.push(request.step);
        let response = match request.step {
            Step::Version => Json(serde_json::json!({"info":{"version": if mode == Mode::WrongVersion { "0.2.0" } else { "0.1.0" }}})).into_response(),
            Step::Inspect if report.exists => Json(call.clone()).into_response(),
            Step::Inspect => error(StatusCode::NOT_FOUND),
            Step::Create => {
                report.exists = mode != Mode::RejectedCreation;
                if mode == Mode::RejectedCreation {
                    error(StatusCode::INTERNAL_SERVER_ERROR)
                } else if mode == Mode::CreationConflict {
                    error(StatusCode::CONFLICT)
                } else if mode == Mode::WrongCreatedResponse {
                    let mut wrong = call.clone();
                    wrong.id = api::calls::CallId::try_from("another-call".to_owned())
                        .map_err(std::io::Error::other)?;
                    Json(wrong).into_response()
                } else if mode == Mode::LostCreationResponse {
                    let stream =
                        futures_util::stream::once(std::future::ready(Err::<&'static str, _>(
                            std::io::Error::other("injected response loss"),
                        )));
                    Response::new(Body::from_stream(stream))
                } else {
                    Json(call.clone()).into_response()
                }
            }
            Step::Snapshot if mode == Mode::SnapshotAndCleanupFailure => {
                error(StatusCode::INTERNAL_SERVER_ERROR)
            }
            Step::Snapshot => {
                let calls = if report.exists && mode != Mode::MissingCall { std::iter::once(call.clone()).collect() } else { Vec::new() };
                let mut line = serde_json::to_vec(&api::calls::CallEvent::Snapshot{ calls })?;
                line.push(b'\n');
                ([("Content-Type","application/x-ndjson")],line).into_response()
            }
            Step::Delete if mode == Mode::SnapshotAndCleanupFailure => {
                error(StatusCode::INTERNAL_SERVER_ERROR)
            }
            Step::Delete if mode == Mode::DeleteIgnored => StatusCode::NO_CONTENT.into_response(),
            Step::Delete if !report.exists => StatusCode::NO_CONTENT.into_response(),
            Step::Delete => {
                report.exists = false;
                StatusCode::NO_CONTENT.into_response()
            }
        };
        request
            .response
            .send(response)
            .map_err(|_| std::io::Error::other("fixture response receiver closed"))?;
    }
    Ok(report)
}

pub async fn run(
    mode: Mode,
) -> Result<(Result<(), crate::http_contract::HttpContractError>, Report), std::io::Error> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let (sender, receiver) = mpsc::channel(8);
    let mut worker = tokio::spawn(respond(receiver, mode));
    let router = Router::new().fallback(request).with_state(sender.clone());
    let (shutdown, stop) = oneshot::channel();
    let mut server = tokio::spawn(
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                if let Err(error) = stop.await {
                    eprintln!("fixture shutdown channel: {error}");
                }
            })
            .into_future(),
    );
    let operation = async {
        let client = Client::new(&format!("http://{address}"), "api", "fixture-password")
            .map_err(std::io::Error::other)?;
        let identifier =
            api::calls::CallId::try_from(ID.to_owned()).map_err(std::io::Error::other)?;
        Ok::<_, std::io::Error>(crate::http_contract::verify(&client, "0.1.0", &identifier).await)
    }
    .await;
    let signal = shutdown
        .send(())
        .map_err(|_| std::io::Error::other("fixture server ended before shutdown"));
    let serving = match Wait::Ready.bounded(&mut server).await {
        Ok(result) => result
            .map_err(std::io::Error::other)
            .and_then(|result| result),
        Err(_) => {
            server.abort();
            let stopped = server.await;
            if stopped.is_err_and(|error| error.is_cancelled()) {
                Err(std::io::Error::other("fixture server shutdown expired"))
            } else {
                Err(std::io::Error::other("fixture server cleanup failed"))
            }
        }
    };
    drop(sender);
    let report = match Wait::Ready.bounded(&mut worker).await {
        Ok(result) => result
            .map_err(std::io::Error::other)
            .and_then(|result| result),
        Err(_) => {
            worker.abort();
            if worker.await.is_err_and(|error| error.is_cancelled()) {
                Err(std::io::Error::other("fixture worker shutdown expired"))
            } else {
                Err(std::io::Error::other("fixture worker cleanup failed"))
            }
        }
    };
    let failures: Vec<_> = [
        signal.as_ref().err(),
        serving.as_ref().err(),
        report.as_ref().err(),
    ]
    .into_iter()
    .flatten()
    .map(ToString::to_string)
    .collect();
    if !failures.is_empty() {
        let primary = match &operation {
            Ok(Ok(())) => "successful HTTP operation".to_owned(),
            Ok(Err(error)) => error.to_string(),
            Err(error) => error.to_string(),
        };
        return Err(std::io::Error::other(format!(
            "{primary}; fixture cleanup: {}",
            failures.join("; ")
        )));
    }
    Ok((operation?, report?))
}
