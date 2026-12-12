use super::{Control, ControlError};
use crate::runner::{WatchFilter, WatchTarget};
use rusterisk_api::{
    diagnosis::{ChannelDiagnosis, EndpointDiagnosis},
    observation::{WatchChange, WatchEntry},
    ChannelId,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Observations {
    channels: BTreeMap<ChannelId, ChannelDiagnosis>,
    endpoints: BTreeMap<String, EndpointDiagnosis>,
}

impl Control {
    pub(crate) fn observations(&self) -> Result<Observations, ControlError> {
        Ok(Observations {
            channels: self
                .diagnose_channels()?
                .into_iter()
                .map(|leg| (leg.id.clone(), leg))
                .collect(),
            endpoints: self
                .diagnose_endpoints()?
                .into_iter()
                .map(|endpoint| (endpoint.resource.clone(), endpoint))
                .collect(),
        })
    }

    pub(crate) fn watch_snapshot(
        &self,
        target: WatchTarget,
    ) -> Result<(WatchFilter, WatchEntry), ControlError> {
        match target {
            WatchTarget::Channel(id) => Ok((
                WatchFilter::Channel(self.key(&id)?),
                WatchEntry::Snapshot {
                    channels: Vec::from([self.diagnose_channel(&id)?]),
                    endpoint: None,
                },
            )),
            WatchTarget::Endpoint(resource) => {
                let selected = self.diagnose_endpoint(&resource)?;
                let channels = selected
                    .channel_ids
                    .iter()
                    .map(|id| self.diagnose_channel(id))
                    .collect::<Result<_, _>>()?;
                Ok((
                    WatchFilter::Endpoint(resource),
                    WatchEntry::Snapshot {
                        channels,
                        endpoint: Some(selected),
                    },
                ))
            }
        }
    }
}

impl Observations {
    pub(crate) fn changes(&self, before: &Self, mut emit: impl FnMut(WatchEntry)) {
        for (id, leg) in &before.channels {
            if self
                .channels
                .get(id)
                .is_none_or(|other| other.generation != leg.generation)
            {
                emit(WatchEntry::Event {
                    event: WatchChange::Ended,
                    channel: Some(leg.clone()),
                    endpoint: None,
                });
            }
        }
        for (id, leg) in &self.channels {
            let event = match before.channels.get(id) {
                Some(prior) if prior == leg => continue,
                Some(prior) if prior.generation == leg.generation => WatchChange::Changed,
                _ => WatchChange::Started,
            };
            emit(WatchEntry::Event {
                event,
                channel: Some(leg.clone()),
                endpoint: None,
            });
        }
        for (name, endpoint) in &before.endpoints {
            if !self.endpoints.contains_key(name) {
                emit(WatchEntry::Event {
                    event: WatchChange::Removed,
                    channel: None,
                    endpoint: Some(endpoint.clone()),
                });
            }
        }
        for (name, endpoint) in &self.endpoints {
            if before.endpoints.get(name).is_some_and(|prior| {
                prior.registration == endpoint.registration
                    && prior.static_contact == endpoint.static_contact
            }) {
                continue;
            }
            emit(WatchEntry::Event {
                event: WatchChange::Contact,
                channel: None,
                endpoint: Some(endpoint.clone()),
            });
        }
    }
}
