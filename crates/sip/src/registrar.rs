use crate::{
    parse_registration_contacts, request_identity::RequestIdentity, ContactError, Engine, Output,
    RegistrationContacts, SignalingRoute, SipError, SipEvent,
};
use rsipstack::sip::{headers::untyped::ToTypedHeader, HeadersExt, Request, Uri};
use rusterisk_config::{Aor, Config, Endpoint};
use rusterisk_core::ContactPresence;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
mod bindings;
mod security;
use bindings::Binding;
pub use bindings::KeptContact;
pub(super) use bindings::{BindingIdentity, Bindings};

/// The contacts that an address keeps after a held change.
#[derive(Debug, PartialEq, Eq)]
pub struct RegistrationUpdate {
    pub address: String,
    pub contacts: Vec<KeptContact>,
}

impl RegistrationUpdate {
    pub fn new(address: String, contacts: Vec<KeptContact>) -> Self {
        Self { address, contacts }
    }
}

#[derive(Default)]
pub(super) struct Saves {
    enabled: bool,
    held: BTreeMap<String, Held>,
}

struct Held {
    account: String,
    identity: RequestIdentity,
    request: Request,
    route: SignalingRoute,
    bindings: Vec<Binding>,
    taken: bool,
}

impl Saves {
    pub(super) fn holds(&self, request: &RequestIdentity) -> bool {
        self.held.values().any(|held| held.identity == *request)
    }

    pub(super) fn len(&self) -> usize {
        self.held.len()
    }

    /// The most contacts that the held changes can add to the current ones.
    fn additions(&self, current: &Bindings, now: u64) -> usize {
        let additions = self.held.iter().map(|(address, held)| {
            let mut replaced = current.of(address);
            replaced.retain(|binding| binding.expires > now);
            held.bindings.len().saturating_sub(replaced.len())
        });
        additions.sum()
    }
}

pub(super) enum Rejection {
    Forbidden,
    NotFound,
    Invalid,
    Unsupported,
    TooManyContacts,
    Capacity,
    StaleSequence,
    Unsaved,
}

impl Rejection {
    pub(super) fn response(self) -> (u16, &'static str) {
        match self {
            Self::Forbidden => (403, "Forbidden"),
            Self::NotFound => (404, "Not Found"),
            Self::Invalid => (400, "Bad Request"),
            Self::Unsupported => (416, "Unsupported URI Scheme"),
            Self::TooManyContacts => (403, "Forbidden"),
            Self::Capacity => (503, "Service Unavailable"),
            Self::StaleSequence | Self::Unsaved => (500, "Server Internal Error"),
        }
    }
}

impl From<ContactError> for Rejection {
    fn from(error: ContactError) -> Self {
        match error {
            ContactError::Invalid | ContactError::Capacity => Self::Invalid,
            ContactError::Unsupported => Self::Unsupported,
        }
    }
}

impl Engine {
    /// Leaves every registration change unanswered and unused until the server saves it.
    pub fn saving_registrations(mut self) -> Self {
        self.saves.enabled = true;
        self
    }

    /// The next held change that the server still has to save.
    pub fn take_registration_update(&mut self) -> Option<RegistrationUpdate> {
        let (address, held) = self.saves.held.iter_mut().find(|(_, held)| !held.taken)?;
        held.taken = true;
        Some(RegistrationUpdate {
            address: address.clone(),
            contacts: held.bindings.iter().map(Binding::kept).collect(),
        })
    }

    /// Applies and answers the held change of an address after the server saved it.
    pub fn registration_saved(&mut self, address: &str, now: u64) -> Result<Output, SipError> {
        let Some(held) = self.saves.held.remove(address) else {
            return Ok(Output::default());
        };
        let (identity, request, route) = (held.identity, held.request, held.route);
        let mut events = Vec::new();
        let before = self.contact_snapshot();
        let accepted = match registered(&self.config, address, &held.account) {
            Some(address) => {
                self.contacts.replace(&address.name, held.bindings);
                self.contacts.expire(now);
                self.contacts.response(address, now)
            }
            None => Err(Rejection::Forbidden),
        };
        self.contact_changes(&before, &mut events);
        let reply = match accepted {
            Ok(extra) => self.render_response(&request, 200, "OK", &extra, "")?,
            Err(rejection) => self.refuse_registration(&request, rejection)?,
        };
        self.cache_reply(identity, request, route, now, reply, events)
    }

    /// Discards and answers the held change of an address that the server could not save.
    pub fn registration_refused(&mut self, address: &str, now: u64) -> Result<Output, SipError> {
        let Some(held) = self.saves.held.remove(address) else {
            return Ok(Output::default());
        };
        let (identity, request, route) = (held.identity, held.request, held.route);
        let reply = self.refuse_registration(&request, Rejection::Unsaved)?;
        self.cache_reply(identity, request, route, now, reply, Vec::new())
    }

    /// Uses the contacts that the server kept from before a restart until their deadlines.
    pub fn restore_registrations(&mut self, kept: Vec<RegistrationUpdate>, now: u64) -> Output {
        let mut output = Output::default();
        let before = self.contact_snapshot();
        for RegistrationUpdate { address, contacts } in kept {
            let current = contacts
                .into_iter()
                .filter(|kept| registered(&self.config, &address, &kept.account).is_some());
            let mut addresses = self.config.aors.iter();
            if let Some(address) = addresses.find(|aor| aor.name == address) {
                self.contacts.restore(address, current.collect(), now);
            }
        }
        self.contact_changes(&before, &mut output.events);
        output
    }

    pub(super) fn contact_snapshot(&self) -> Vec<bool> {
        self.config
            .endpoints
            .iter()
            .map(|endpoint| self.contacts.present(&endpoint.aors))
            .collect()
    }

    pub(super) fn contact_changes(&self, before: &[bool], events: &mut Vec<SipEvent>) {
        for (endpoint, before) in self.config.endpoints.iter().zip(before) {
            let present = self.contacts.present(&endpoint.aors);
            if *before != present {
                events.push(SipEvent::EndpointContact {
                    endpoint: endpoint.name.clone(),
                    generation: self.configuration_generation,
                    presence: if present {
                        ContactPresence::Present
                    } else {
                        ContactPresence::Absent
                    },
                });
            }
        }
    }

    pub(super) fn register(
        &mut self,
        request: &Request,
        endpoint: &Endpoint,
        identity: &RequestIdentity,
        route: SignalingRoute,
        now: u64,
        events: &mut Vec<SipEvent>,
    ) -> Result<Option<Vec<u8>>, SipError> {
        let to = request.to_header()?.typed()?;
        let address = match address(&self.config, endpoint, &to.uri) {
            Ok(address) => address,
            Err(rejection) => return self.refuse_registration(request, rejection).map(Some),
        };
        let account = account(&self.config, endpoint);
        let prepared = (|| {
            let mut expiration = None;
            for header in request
                .headers
                .iter()
                .filter(|header| header.name().eq_ignore_ascii_case("Expires"))
            {
                if expiration.is_some()
                    || header.value().is_empty()
                    || !header.value().bytes().all(|byte| byte.is_ascii_digit())
                {
                    return Err(Rejection::Invalid);
                }
                expiration = Some(
                    header
                        .value()
                        .parse::<u32>()
                        .map_err(|_| Rejection::Invalid)?,
                );
            }
            let contacts = parse_registration_contacts(
                request
                    .headers
                    .iter()
                    .filter(|header| header.name().eq_ignore_ascii_case("Contact"))
                    .map(|header| header.value()),
                expiration,
            )?;
            security::validate(request, &contacts)?;
            let saved = self.saves.enabled && !matches!(contacts, RegistrationContacts::Query);
            if saved && self.saves.held.contains_key(&address.name) {
                return Err(Rejection::Unsaved);
            }
            let sequence = request
                .cseq_header()
                .map_err(|_| Rejection::Invalid)?
                .typed()
                .map_err(|_| Rejection::Invalid)?
                .seq;
            let call_id = request
                .call_id_header()
                .map_err(|_| Rejection::Invalid)?
                .value();
            let candidate = self.contacts.prepare(
                &bindings::Update {
                    address,
                    account: &account,
                    route,
                    now,
                    call_id,
                    sequence,
                    protocol: self.protocol,
                    reserved: self.saves.additions(&self.contacts, now),
                },
                contacts,
            )?;
            let extra = candidate.response(address, now)?;
            Ok((candidate, extra, saved))
        })();
        let (candidate, extra, saved) = match prepared {
            Ok(prepared) => prepared,
            Err(rejection) => return self.refuse_registration(request, rejection).map(Some),
        };
        let reply = match self.render_response(request, 200, "OK", &extra, "") {
            Ok(reply) => reply,
            Err(SipError::Capacity) => {
                return self
                    .refuse_registration(request, Rejection::Capacity)
                    .map(Some)
            }
            Err(error) => return Err(error),
        };
        if saved {
            let held = Held {
                account,
                identity: identity.clone(),
                request: request.clone(),
                route,
                bindings: candidate.of(&address.name),
                taken: false,
            };
            self.saves.held.insert(address.name.clone(), held);
            return Ok(None);
        }
        let before = self.contact_snapshot();
        self.contacts = candidate;
        self.contact_changes(&before, events);
        Ok(Some(reply))
    }

    fn refuse_registration(
        &self,
        request: &Request,
        rejection: Rejection,
    ) -> Result<Vec<u8>, SipError> {
        let extra = if matches!(rejection, Rejection::Unsaved) {
            "Retry-After: 1\r\n"
        } else {
            ""
        };
        let (code, reason) = rejection.response();
        self.render_response(request, code, reason, extra, "")
    }
}

/// Identifies an endpoint and its credentials by a digest that no phone can log in with.
fn account(config: &Config, endpoint: &Endpoint) -> String {
    let mut digest = Sha256::new_with_prefix("rusterisk contact account");
    digest.update(Sha256::digest(&endpoint.name));
    let mut accounts = config.auth.iter();
    if let Some(auth) = accounts.find(|auth| auth.name == endpoint.auth) {
        for part in [&auth.username, auth.inbound_realm(), auth.password.expose()] {
            digest.update(Sha256::digest(part));
        }
    }
    let bytes = <[u8; 32]>::from(digest.finalize());
    bytes.map(|byte| format!("{byte:02x}")).concat()
}

fn registered<'a>(config: &'a Config, address: &str, owner: &str) -> Option<&'a Aor> {
    let mut endpoints = config.endpoints.iter();
    let registers = endpoints.any(|endpoint| {
        endpoint.aors.iter().any(|aor| aor == address) && account(config, endpoint) == owner
    });
    let mut addresses = config.aors.iter();
    addresses.find(|aor| registers && aor.name == address)
}

pub(super) fn address<'a>(
    config: &'a Config,
    endpoint: &Endpoint,
    target: &Uri,
) -> Result<&'a Aor, Rejection> {
    if endpoint.aors.is_empty() {
        return Err(Rejection::Forbidden);
    }
    let user = target.user().ok_or(Rejection::NotFound)?;
    let aor = config
        .aors
        .iter()
        .find(|aor| aor.name == user && endpoint.aors.contains(&aor.name))
        .ok_or(Rejection::NotFound)?;
    if aor.max_contacts == 0 {
        return Err(Rejection::Forbidden);
    }
    Ok(aor)
}
