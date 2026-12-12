use crate::{http::Remote, Error};
use serde::{Deserialize, Serialize};

pub enum Inspection {
    Status,
    Endpoints,
    Endpoint(String),
    Channels,
    Channel(String),
}

#[derive(Deserialize, Serialize)]
struct Endpoint {
    resource: String,
    registration: String,
    available: bool,
    static_contact: bool,
    channel_ids: Vec<String>,
}

#[derive(Deserialize)]
struct Channel {
    id: String,
    endpoint: String,
    state: String,
    creationtime: String,
    bridge_id: Option<String>,
}

#[derive(Serialize)]
struct Leg {
    kind: &'static str,
    id: String,
    endpoint: String,
    state: String,
    creationtime: String,
    bridge_ids: Vec<String>,
}

fn encode(value: &impl Serialize) -> Result<String, Error> {
    serde_json::to_string(value)
        .map_err(|_| Error::Response("Could not encode the inspection result"))
}

fn endpoint_text(endpoint: &Endpoint) -> String {
    format!(
        "{}  available {}  registration {}  fixed contact {}  channels [{}]",
        endpoint.resource.escape_debug(),
        endpoint.available,
        endpoint.registration.escape_debug(),
        endpoint.static_contact,
        endpoint.channel_ids.join(", ").escape_debug()
    )
}

fn leg_text(leg: &Leg) -> String {
    format!(
        "Call leg {}  {}  {}  created {}  bridges [{}]",
        leg.id.escape_debug(),
        leg.endpoint.escape_debug(),
        leg.state.escape_debug(),
        leg.creationtime.escape_debug(),
        leg.bridge_ids.join(", ").escape_debug()
    )
}

fn list<T: Serialize>(
    items: &[T],
    json: bool,
    empty: &str,
    row: fn(&T) -> String,
) -> Result<String, Error> {
    if json {
        return encode(&items);
    }
    if items.is_empty() {
        return Ok(empty.to_owned());
    }
    Ok(items.iter().map(row).collect::<Vec<_>>().join("\n"))
}

impl Inspection {
    pub(super) async fn read(&self, remote: &Remote<'_>, json: bool) -> Result<String, Error> {
        match self {
            Self::Status => {
                let server = remote.status().await?;
                if json {
                    return encode(&server);
                }
                Ok(format!(
                    "Server version {}\nStarted {}",
                    server.version.escape_debug(),
                    server.startup_time.escape_debug()
                ))
            }
            Self::Endpoints => {
                let rows: Vec<Endpoint> = remote
                    .get(&["rusterisk", "diagnostics", "endpoints"])
                    .await?;
                list(&rows, json, "No endpoints.", endpoint_text)
            }
            Self::Endpoint(resource) => {
                let row: Endpoint = remote
                    .get(&["rusterisk", "diagnostics", "endpoints", resource])
                    .await?;
                if row.resource != *resource {
                    return Err(Error::Response(
                        "Endpoint identity differs from the request",
                    ));
                }
                if json {
                    encode(&row)
                } else {
                    Ok(endpoint_text(&row))
                }
            }
            Self::Channels => {
                let channels: Vec<Channel> = remote
                    .get(&["rusterisk", "diagnostics", "channels"])
                    .await?;
                let legs: Vec<_> = channels.into_iter().map(leg).collect();
                list(&legs, json, "No active call legs.", leg_text)
            }
            Self::Channel(id) => {
                let channel: Channel = remote
                    .get(&["rusterisk", "diagnostics", "channels", id])
                    .await?;
                if channel.id != *id {
                    return Err(Error::Response("Channel identity differs from the request"));
                }
                let row = leg(channel);
                if json {
                    encode(&row)
                } else {
                    Ok(leg_text(&row))
                }
            }
        }
    }
}

fn leg(channel: Channel) -> Leg {
    Leg {
        kind: "call_leg",
        id: channel.id,
        endpoint: channel.endpoint,
        state: channel.state,
        creationtime: channel.creationtime,
        bridge_ids: channel.bridge_id.into_iter().collect(),
    }
}
