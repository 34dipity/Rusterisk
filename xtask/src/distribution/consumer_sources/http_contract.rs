use rusterisk_client::{
    api::calls::{CallEvent, CallId, CallRequest, CallSnapshot, CallState},
    Client, Error,
};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
enum Operation {
    Version,
    Preflight,
    Create,
    Inspect,
    Snapshot,
    Delete,
    Absent,
    FinalSnapshot,
    Workflow,
    Cleanup,
}

impl Operation {
    fn label(self) -> &'static str {
        match self {
            Self::Version => "call contract version",
            Self::Preflight => "call preflight",
            Self::Create => "originate call",
            Self::Inspect => "inspect call",
            Self::Snapshot => "call snapshot",
            Self::Delete => "delete call",
            Self::Absent => "confirm call absence",
            Self::FinalSnapshot => "confirm snapshot absence",
            Self::Workflow => "request workflow",
            Self::Cleanup => "cleanup workflow",
        }
    }
}

#[derive(Debug)]
enum FailureKind {
    Status(u16),
    Request,
    Response,
    Deadline,
}

#[derive(Debug)]
struct Failure {
    operation: Operation,
    kind: FailureKind,
}

impl Failure {
    fn request(operation: Operation, error: Error) -> Self {
        Self {
            operation,
            kind: match error {
                Error::Api { status, .. } => FailureKind::Status(status),
                Error::Invalid(_)
                | Error::Id(_)
                | Error::Io(_)
                | Error::Transport(_)
                | Error::Json(_)
                | Error::Capacity
                | Error::Closed
                | Error::Timeout => FailureKind::Request,
            },
        }
    }

    fn response(operation: Operation) -> Self {
        Self {
            operation,
            kind: FailureKind::Response,
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: ", self.operation.label())?;
        match self.kind {
            FailureKind::Status(status) => write!(formatter, "HTTP {status}"),
            FailureKind::Request => formatter.write_str("request failed"),
            FailureKind::Response => formatter.write_str("response contract failed"),
            FailureKind::Deadline => formatter.write_str("deadline expired"),
        }
    }
}

#[derive(Debug)]
pub struct HttpContractError {
    operation: Option<Failure>,
    cleanup: Option<Failure>,
}

impl std::fmt::Display for HttpContractError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(operation) = &self.operation {
            write!(formatter, "SDK HTTP {operation}")?;
        }
        if let Some(cleanup) = &self.cleanup {
            if self.operation.is_some() {
                formatter.write_str("; ")?;
            }
            write!(formatter, "SDK HTTP cleanup {cleanup}")?;
        }
        Ok(())
    }
}
impl std::error::Error for HttpContractError {}

enum Reservation {
    Unclaimed,
    Attempted,
}

fn matches_request(call: &CallSnapshot, identifier: &CallId) -> bool {
    call.id == *identifier && call.from == "101" && call.number == "102"
}

async fn snapshot(client: &Client, operation: Operation) -> Result<Vec<CallSnapshot>, Failure> {
    let mut events = client
        .events()
        .await
        .map_err(|error| Failure::request(operation, error))?;
    match events
        .next()
        .await
        .map_err(|error| Failure::request(operation, error))?
    {
        Some(CallEvent::Snapshot { calls }) => Ok(calls),
        _ => Err(Failure::response(operation)),
    }
}

async fn operation(
    client: &Client,
    version: &str,
    identifier: &CallId,
    reservation: &mut Reservation,
) -> Result<(), Failure> {
    let actual = client
        .call_api_version()
        .await
        .map_err(|error| Failure::request(Operation::Version, error))?;
    if actual != version {
        return Err(Failure::response(Operation::Version));
    }
    match client.call(identifier).await {
        Err(Error::Api { status: 404, .. }) => {}
        Err(error) => return Err(Failure::request(Operation::Preflight, error)),
        Ok(_) => return Err(Failure::response(Operation::Preflight)),
    }
    *reservation = Reservation::Attempted;
    let request = CallRequest {
        from: "101".into(),
        number: "102".into(),
    };
    let created = match client.originate(identifier, &request).await {
        Ok(call) => call,
        Err(error @ Error::Api { status: 409, .. }) => {
            *reservation = Reservation::Unclaimed;
            return Err(Failure::request(Operation::Create, error));
        }
        Err(error) => return Err(Failure::request(Operation::Create, error)),
    };
    if !matches_request(&created, identifier) || created.state != CallState::Calling {
        return Err(Failure::response(Operation::Create));
    }
    let replay = client
        .originate(identifier, &request)
        .await
        .map_err(|error| Failure::request(Operation::Create, error))?;
    if !matches_request(&replay, identifier) {
        return Err(Failure::response(Operation::Create));
    }
    let live = match client.call(identifier).await {
        Ok(call) if matches_request(&call, identifier) && replay.state != CallState::Ended => true,
        Err(Error::Api { status: 404, .. }) => false,
        Err(error) => return Err(Failure::request(Operation::Inspect, error)),
        Ok(_) => return Err(Failure::response(Operation::Inspect)),
    };
    let calls = snapshot(client, Operation::Snapshot).await?;
    let mut matches = calls.iter().filter(|call| call.id == *identifier);
    if let Some(call) = matches.next() {
        if !live || !matches_request(call, identifier) || matches.next().is_some() {
            return Err(Failure::response(Operation::Snapshot));
        }
    } else if live {
        match client.call(identifier).await {
            Err(Error::Api { status: 404, .. }) => {}
            Err(error) => return Err(Failure::request(Operation::Inspect, error)),
            Ok(_) => return Err(Failure::response(Operation::Snapshot)),
        }
    }
    Ok(())
}

async fn cleanup(client: &Client, identifier: &CallId) -> Result<(), Failure> {
    client
        .end_call(identifier)
        .await
        .map_err(|error| Failure::request(Operation::Delete, error))?;
    match client.call(identifier).await {
        Err(Error::Api { status: 404, .. }) => {}
        Err(error) => return Err(Failure::request(Operation::Absent, error)),
        Ok(_) => return Err(Failure::response(Operation::Absent)),
    }
    if snapshot(client, Operation::FinalSnapshot)
        .await?
        .iter()
        .any(|call| call.id == *identifier)
    {
        return Err(Failure::response(Operation::FinalSnapshot));
    }
    Ok(())
}

pub async fn verify(
    client: &Client,
    version: &str,
    identifier: &CallId,
) -> Result<(), HttpContractError> {
    let mut reservation = Reservation::Unclaimed;
    let operation = match tokio::time::timeout(
        Duration::from_secs(30),
        operation(client, version, identifier, &mut reservation),
    )
    .await
    {
        Ok(result) => result.err(),
        Err(_) => Some(Failure {
            operation: Operation::Workflow,
            kind: FailureKind::Deadline,
        }),
    };
    let cleanup = match reservation {
        Reservation::Unclaimed => None,
        Reservation::Attempted => {
            match tokio::time::timeout(Duration::from_secs(20), cleanup(client, identifier)).await {
                Ok(result) => result.err(),
                Err(_) => Some(Failure {
                    operation: Operation::Cleanup,
                    kind: FailureKind::Deadline,
                }),
            }
        }
    };
    if operation.is_some() || cleanup.is_some() {
        Err(HttpContractError { operation, cleanup })
    } else {
        Ok(())
    }
}
