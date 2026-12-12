use super::{Control, ControlError};
use rusterisk_api::diagnosis::{EndpointDiagnosis, Registration};
use rusterisk_config::Config;
use rusterisk_core::ContactPresence;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndpointKey {
    pub resource: String,
    pub generation: u64,
}

struct Route {
    static_contact: bool,
    contact: ContactPresence,
}

impl Route {
    fn registration(&self) -> Registration {
        match self.contact {
            ContactPresence::Present => Registration::Present,
            ContactPresence::Absent => Registration::Absent,
        }
    }
    fn available(&self) -> bool {
        self.static_contact || self.contact == ContactPresence::Present
    }
}

pub(super) struct Endpoints {
    generation: u64,
    routes: BTreeMap<String, Route>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            generation: 1,
            routes: BTreeMap::new(),
        }
    }
}

impl Endpoints {
    pub(super) fn diagnose(&self, resource: Option<&str>) -> rusterisk_api::diagnosis::Destination {
        use rusterisk_api::diagnosis::Destination;
        let route = resource.and_then(|resource| self.routes.get(resource));
        Destination {
            endpoint: resource.map(str::to_owned),
            static_contact: route.map(|r| r.static_contact),
            registration: route.map_or(Registration::Unknown, Route::registration),
            available: route.map(Route::available).or(resource.map(|_| false)),
        }
    }

    pub(super) fn configured(config: &Config) -> Self {
        let routes: BTreeMap<_, _> = config
            .endpoints
            .iter()
            .map(|endpoint| {
                let static_contact = endpoint.aors.iter().any(|name| {
                    config
                        .aors
                        .iter()
                        .any(|aor| aor.name == *name && aor.contact.is_some())
                });
                (
                    endpoint.name.clone(),
                    Route {
                        static_contact,
                        contact: ContactPresence::Absent,
                    },
                )
            })
            .collect();
        Self {
            generation: 1,
            routes,
        }
    }

    pub(super) fn prepare_configuration(&self, config: &Config) -> Result<Self, ControlError> {
        let generation = self
            .generation
            .checked_add(1)
            .ok_or(ControlError::Capacity)?;
        let mut replacement = Self::configured(config);
        replacement.generation = generation;
        Ok(replacement)
    }

    pub(super) fn preserve_contacts(&mut self, current: &Self) {
        for (name, route) in &mut self.routes {
            if let Some(current) = current.routes.get(name) {
                route.contact = current.contact;
            }
        }
    }

    pub(super) fn observe(&mut self, key: &EndpointKey, contact: ContactPresence) {
        if key.generation == self.generation {
            if let Some(route) = self.routes.get_mut(&key.resource) {
                route.contact = contact;
            }
        }
    }
}

impl Control {
    pub(crate) fn diagnose_endpoints(&self) -> Result<Vec<EndpointDiagnosis>, ControlError> {
        self.endpoints
            .routes
            .keys()
            .map(|name| self.diagnose_endpoint(name))
            .collect()
    }

    pub(crate) fn diagnose_endpoint(&self, name: &str) -> Result<EndpointDiagnosis, ControlError> {
        let route = self
            .endpoints
            .routes
            .get(name)
            .ok_or(ControlError::NotFound("Endpoint not found"))?;
        let channel_ids = self
            .channels
            .iter()
            .filter(|(_, entry)| entry.endpoint == name)
            .map(|(id, _)| id.clone())
            .collect();
        Ok(EndpointDiagnosis {
            resource: name.into(),
            registration: route.registration(),
            available: route.available(),
            static_contact: route.static_contact,
            channel_ids,
        })
    }

    pub fn endpoint_key(&self, resource: &str) -> Result<EndpointKey, ControlError> {
        if !self.endpoints.routes.contains_key(resource) {
            return Err(ControlError::NotFound("Endpoint not found"));
        }
        Ok(EndpointKey {
            resource: resource.into(),
            generation: self.endpoints.generation,
        })
    }
}
