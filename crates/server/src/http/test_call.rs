use super::{credentials, error, parameters};
use crate::{
    media::{MediaPort, ProbeProgress},
    runner::{ProbeLease, ProbeState},
    ControlError, Controller,
};
use axum::{
    body::{Body, Bytes},
    extract::{Path, State},
    http::{header, HeaderMap, Uri},
    response::{IntoResponse, Response},
    routing::post,
    Router,
};
use futures_util::StreamExt;
use rusterisk_api::test_call::{
    TestCallOutcome as Outcome, TestCallResult, DEFAULT_SECONDS, MAX_SECONDS, PATH,
};
use std::{collections::BTreeMap, time::Duration};
use tokio::time::{timeout_at, Instant};

pub(super) fn router(controller: Controller, media: Option<MediaPort>) -> Router {
    Router::new()
        .route(PATH, post(start))
        .with_state((controller, media))
}

struct Probe {
    media: MediaPort,
    lease: ProbeLease,
    deadline: Instant,
}

impl Probe {
    async fn run(mut self) -> TestCallResult {
        let mut result = TestCallResult {
            channel_id: self.lease.key.id.clone(),
            accepted: true,
            answered: false,
            signal_verified: false,
            outcome: Outcome::NotAccepted,
        };
        loop {
            match *self.lease.progress.borrow_and_update() {
                ProbeState::Calling => {}
                ProbeState::Answered => break,
                ProbeState::Ended(cause) => {
                    result.outcome = match cause {
                        17 => Outcome::Busy,
                        18 | 19 => Outcome::NoAnswer,
                        _ => Outcome::CallEnded,
                    };
                    return result;
                }
            }
            if !matches!(
                timeout_at(self.deadline, self.lease.progress.changed()).await,
                Ok(Ok(()))
            ) {
                result.outcome = Outcome::NoAnswer;
                return result;
            }
        }
        result.answered = true;
        let Ok(mut audio) = self.media.test_signal(self.lease.key.clone()) else {
            result.outcome = Outcome::MediaUnavailable;
            return result;
        };
        result.outcome = loop {
            if *audio.borrow_and_update() == ProbeProgress::Verified {
                break Outcome::Verified;
            }
            tokio::select! {
                biased;
                _deadline = tokio::time::sleep_until(self.deadline) => break match *audio.borrow() {
                    ProbeProgress::Silent => Outcome::Silent,
                    ProbeProgress::OtherAudio => Outcome::SignalMismatch,
                    ProbeProgress::Verified => Outcome::Verified,
                },
                changed = audio.changed() => if changed.is_err() { break Outcome::CallEnded; },
                _progress = self.lease.progress.changed() => break Outcome::CallEnded,
            }
        };
        result.signal_verified = result.outcome == Outcome::Verified;
        result
    }
}

async fn start(
    State((controller, media)): State<(Controller, Option<MediaPort>)>,
    Path((technology, resource)): Path<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let prepare = async {
        let auth = credentials(&headers, &BTreeMap::new())?;
        let origin = headers
            .get(header::ORIGIN)
            .map(|h| h.to_str().map(str::to_owned))
            .transpose()
            .map_err(|_| ControlError::Forbidden)?;
        controller
            .authorize(auth.clone(), origin.clone(), false)
            .await?;
        if technology != "PJSIP" || !rusterisk_api::is_valid_resource_id(&resource) {
            return Err(ControlError::Invalid(
                "Select a configured PJSIP echo endpoint",
            ));
        }
        let mut query = parameters(&uri)?;
        let seconds = query
            .remove("deadline_seconds")
            .map(|value| value.parse::<u16>())
            .transpose()
            .map_err(|_| ControlError::Invalid("Invalid test call deadline"))?
            .unwrap_or(DEFAULT_SECONDS);
        if !query.is_empty() || !(1..=MAX_SECONDS).contains(&seconds) {
            return Err(ControlError::Invalid("Invalid test call options"));
        }
        let deadline = Instant::now() + Duration::from_secs(u64::from(seconds));
        let media = media.ok_or(ControlError::Unsupported)?;
        let lease = controller
            .start_probe(auth, origin, resource, seconds)
            .await?;
        Ok(Probe {
            media,
            lease,
            deadline,
        })
    }
    .await;
    let probe = match prepare {
        Ok(probe) => probe,
        Err(problem) => return error(problem),
    };
    let initial = futures_util::stream::iter(std::iter::once(Ok::<Bytes, serde_json::Error>(
        Bytes::from_static(b" "),
    )));
    let result = futures_util::stream::once(async move {
        serde_json::to_vec(&probe.run().await).map(Bytes::from)
    });
    (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Body::from_stream(initial.chain(result)),
    )
        .into_response()
}
