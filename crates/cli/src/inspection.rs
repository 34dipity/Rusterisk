use crate::{http::Remote, Error};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    name: String,
    state: String,
    creationtime: String,
}

#[derive(Deserialize)]
struct Bridge {
    id: String,
    channels: Vec<String>,
}

#[derive(Serialize)]
struct Leg {
    kind: &'static str,
    id: String,
    name: String,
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
        leg.name.escape_debug(),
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
                let channels = remote.get(&["ari", "channels"]).await?;
                let legs = legs(remote, channels).await?;
                list(&legs, json, "No active call legs.", leg_text)
            }
            Self::Channel(id) => {
                let channel: Channel = remote.get(&["ari", "channels", id]).await?;
                if channel.id != *id {
                    return Err(Error::Response("Channel identity differs from the request"));
                }
                let row = leg(channel, &mut memberships(remote).await?);
                if json {
                    encode(&row)
                } else {
                    Ok(leg_text(&row))
                }
            }
        }
    }
}

async fn memberships(remote: &Remote<'_>) -> Result<BTreeMap<String, Vec<String>>, Error> {
    let bridges: Vec<Bridge> = remote.get(&["ari", "bridges"]).await?;
    let mut by_channel: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for bridge in bridges {
        for id in bridge.channels {
            by_channel.entry(id).or_default().push(bridge.id.clone());
        }
    }
    Ok(by_channel)
}

fn leg(channel: Channel, memberships: &mut BTreeMap<String, Vec<String>>) -> Leg {
    let mut bridge_ids = memberships.remove(&channel.id).unwrap_or_default();
    bridge_ids.sort();
    bridge_ids.dedup();
    Leg {
        kind: "call_leg",
        id: channel.id,
        name: channel.name,
        state: channel.state,
        creationtime: channel.creationtime,
        bridge_ids,
    }
}

async fn legs(remote: &Remote<'_>, channels: Vec<Channel>) -> Result<Vec<Leg>, Error> {
    if channels.is_empty() {
        return Ok(Vec::new());
    }
    let mut memberships = memberships(remote).await?;
    Ok(channels
        .into_iter()
        .map(|channel| leg(channel, &mut memberships))
        .collect())
}
