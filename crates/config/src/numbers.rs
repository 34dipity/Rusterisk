use crate::{
    Aor, Auth, Codec, Config, ConfigError, Dtmf, Endpoint, Http, Protocol, Rtp, Secret, Transport,
    MAX_FILE,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use toml::Spanned;

mod routes;
pub use routes::{AppPermissions, CallRoute, Delegation, Destination};
use routes::{PrefixRoute, Route};

use crate::FILE;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhoneRoutes {
    extensions: BTreeSet<String>,
    rings: BTreeMap<String, RingGroup>,
    routes: BTreeMap<String, BTreeMap<String, CallRoute>>,
    prefixes: BTreeMap<String, BTreeMap<String, PrefixRoute>>,
    apps: BTreeMap<String, AppPermissions>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RingGroup {
    pub members: Vec<String>,
    pub timeout: u16,
    pub busy: Option<String>,
    pub no_answer: Option<String>,
}

impl PhoneRoutes {
    pub fn ring(&self, number: &str) -> Option<&RingGroup> {
        self.rings.get(number)
    }

    fn compile(settings: &Settings, source: &Source<'_>) -> Result<Self, ConfigError> {
        let extensions: BTreeSet<_> = settings.extensions.keys().cloned().collect();
        source.limit(&settings.groups, 64, "ring groups")?;
        let mut rings = BTreeMap::new();
        let mut forwards = BTreeMap::new();
        for (name, phone) in &settings.extensions {
            let phone = phone.get_ref();
            let targets = [phone.busy.as_ref(), phone.no_answer.as_ref()];
            let ring = settings.ring(
                source,
                name,
                Vec::from([name.clone()]),
                phone.timeout.as_ref(),
                targets,
            )?;
            forwards.insert(name.as_str(), targets);
            rings.insert(name.clone(), ring);
        }
        for (name, group) in &settings.groups {
            if !number(name) || extensions.contains(name) {
                return Err(source.error(group.span().start, "expected a distinct group number"));
            }
            let group = group.get_ref();
            let members = group.members.get_ref();
            let mut seen = BTreeSet::new();
            if !(1..=16).contains(&members.len())
                || members
                    .iter()
                    .any(|member| !extensions.contains(member) || !seen.insert(member))
            {
                return Err(source.error(
                    group.members.span().start,
                    "a group needs 1 to 16 distinct extensions",
                ));
            }
            let targets = [group.busy.as_ref(), group.no_answer.as_ref()];
            let ring = settings.ring(
                source,
                name,
                members.clone(),
                group.timeout.as_ref(),
                targets,
            )?;
            forwards.insert(name.as_str(), targets);
            rings.insert(name.clone(), ring);
        }

        source.check_forwarding(forwards)?;
        let mut result = Self {
            extensions,
            rings,
            ..Self::default()
        };
        result.add_routes(settings, source)?;
        result.add_apps(settings, source)?;
        Ok(result)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    sip: Option<SocketAddr>,
    audio_ports: Option<Spanned<AudioPorts>>,
    http: Option<Spanned<SocketAddr>>,
    https: Option<crate::TlsFiles>,
    management: Option<Management>,
    #[serde(default)]
    origins: Vec<Spanned<String>>,
    extensions: BTreeMap<String, Spanned<Phone>>,
    #[serde(default)]
    groups: BTreeMap<String, Spanned<Group>>,
    #[serde(default)]
    trunks: BTreeMap<String, Spanned<Trunk>>,
    #[serde(default)]
    routes: Vec<Spanned<Route>>,
    #[serde(default)]
    applications: BTreeMap<String, Spanned<routes::App>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AudioPorts {
    first: u16,
    last: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Management {
    username: Spanned<String>,
    password: Spanned<String>,
    #[serde(default)]
    read_only: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trunk {
    username: Spanned<String>,
    password: Spanned<String>,
    contact: Option<Spanned<String>>,
    contact_user: Option<Spanned<String>>,
    registrar: Option<Spanned<String>>,
    address: Option<Spanned<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Phone {
    #[serde(default)]
    webrtc: bool,
    username: Option<Spanned<String>>,
    aor: Option<Spanned<String>>,
    password: Spanned<String>,
    timeout: Option<Spanned<u16>>,
    busy: Option<Spanned<String>>,
    no_answer: Option<Spanned<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    members: Spanned<Vec<String>>,
    timeout: Option<Spanned<u16>>,
    busy: Option<Spanned<String>>,
    no_answer: Option<Spanned<String>>,
}

type ForwardTargets<'a> = [Option<&'a Spanned<String>>; 2];

impl Settings {
    fn ring(
        &self,
        source: &Source<'_>,
        name: &str,
        members: Vec<String>,
        timeout: Option<&Spanned<u16>>,
        [busy, no_answer]: ForwardTargets<'_>,
    ) -> Result<RingGroup, ConfigError> {
        let check = |target: &Spanned<String>| {
            let number = target.get_ref();
            if number == name
                || !(self.extensions.contains_key(number) || self.groups.contains_key(number))
            {
                return Err(source.error(target.span().start, "expected a different local number"));
            }
            Ok(number.clone())
        };
        Ok(RingGroup {
            members,
            timeout: source.timeout(timeout, 15)?,
            busy: busy.map(check).transpose()?,
            no_answer: no_answer.map(check).transpose()?,
        })
    }
}

struct Source<'a>(&'a str);

impl Source<'_> {
    fn check_forwarding(
        &self,
        mut pending: BTreeMap<&str, ForwardTargets<'_>>,
    ) -> Result<(), ConfigError> {
        let mut active = BTreeSet::new();
        let mut path = Vec::with_capacity(pending.len());
        while let Some((number, targets)) = pending.pop_first() {
            active.insert(number);
            path.push((number, targets.into_iter().flatten()));
            while let Some((from, targets)) = path.last_mut() {
                let Some(target) = targets.next() else {
                    active.remove(*from);
                    path.pop();
                    continue;
                };
                let name = target.get_ref().as_str();
                if active.contains(name) {
                    return Err(self.error(target.span().start, "forwarding loop"));
                }
                if let Some((next, targets)) = pending.remove_entry(name) {
                    active.insert(next);
                    path.push((next, targets.into_iter().flatten()));
                }
            }
        }
        Ok(())
    }

    fn limit<T>(
        &self,
        entries: &BTreeMap<String, Spanned<T>>,
        maximum: usize,
        object: &str,
    ) -> Result<(), ConfigError> {
        if entries.len() > maximum {
            let mut offsets: Vec<_> = entries.values().map(|entry| entry.span().start).collect();
            offsets.sort_unstable();
            return Err(self.error(offsets[maximum], &format!("at most {maximum} {object}")));
        }
        Ok(())
    }

    fn timeout(&self, value: Option<&Spanned<u16>>, default: u16) -> Result<u16, ConfigError> {
        match value {
            Some(seconds) if (1..=300).contains(seconds.get_ref()) => Ok(*seconds.get_ref()),
            Some(seconds) => {
                Err(self.error(seconds.span().start, "timeout must be 1 to 300 seconds"))
            }
            None => Ok(default),
        }
    }

    fn error(&self, offset: usize, reason: &str) -> ConfigError {
        let line = self
            .0
            .bytes()
            .take(offset)
            .filter(|byte| *byte == b'\n')
            .count()
            + 1;
        ConfigError::at(FILE, line, reason)
    }
}

fn object_name(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn number(text: &str) -> bool {
    (1..=32).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

enum RegistrationTarget {
    Phone {
        aor: String,
        webrtc: bool,
    },
    Trunk {
        aor: String,
        contact: Option<String>,
    },
}

impl Config {
    pub fn phone_routes(&self) -> &PhoneRoutes {
        &self.numbers
    }

    pub fn bind_phone_realm(&mut self, identifier: [u8; 16]) {
        let realm = format!("rusterisk.{:032x}.invalid", u128::from_be_bytes(identifier));
        for auth in &mut self.auth {
            if auth.inbound_realm() == Auth::DEFAULT_INBOUND_REALM
                && self
                    .endpoints
                    .iter()
                    .any(|endpoint| endpoint.auth == auth.name)
            {
                auth.realm.clone_from(&realm);
            }
        }
    }

    pub fn http_enabled(&self) -> bool {
        !self.users.is_empty()
            || !self.numbers.apps.is_empty()
            || self
                .transports
                .iter()
                .any(|t| matches!(t.protocol, Protocol::Ws | Protocol::Wss))
    }

    fn add_endpoint(
        &mut self,
        source: &Source<'_>,
        name: String,
        username: String,
        password: Spanned<String>,
        target: RegistrationTarget,
    ) -> Result<(), ConfigError> {
        if !(1..=256).contains(&password.get_ref().len())
            || password.get_ref().chars().any(char::is_control)
        {
            return Err(source.error(password.span().start, "invalid password"));
        }
        let (aor, contact, webrtc, trunk) = match target {
            RegistrationTarget::Phone { aor, webrtc } => (aor, None, webrtc, false),
            RegistrationTarget::Trunk { aor, contact } => (aor, contact, false, true),
        };
        let mut auth = Auth {
            name: name.clone(),
            username,
            password: Secret(password.into_inner()),
            realm: Auth::DEFAULT_INBOUND_REALM.into(),
            supported_algorithms_uas: Default::default(),
        };
        let mut outbound_auth = Vec::new();
        if trunk {
            outbound_auth.push(name.clone());
            self.auth.push(Auth {
                realm: String::new(),
                ..auth.clone()
            });
            auth.name = format!("inbound.{name}");
        }
        let auth_name = auth.name.clone();
        self.auth.push(auth);
        self.aors.push(Aor {
            name: aor.clone(),
            max_contacts: u16::from(contact.is_none()),
            remove_existing: contact.is_none(),
            contact,
            minimum_expiration: 60,
            default_expiration: 3600,
            maximum_expiration: 7200,
        });
        self.endpoints.push(Endpoint {
            name: name.clone(),
            transport: if webrtc { "browser" } else { "udp" }.into(),
            auth: auth_name,
            outbound_auth,
            aors: Vec::from([aor]),
            context: name,
            allow_transfer: !trunk,
            refer_blind_progress: true,
            codecs: if webrtc {
                Vec::from([Codec::Pcmu])
            } else {
                Vec::from([Codec::Pcmu, Codec::Pcma])
            },
            webrtc,
            dtmf: if webrtc { Dtmf::Info } else { Dtmf::Rfc4733 },
        });
        Ok(())
    }

    pub fn from_toml(text: &str) -> Result<Self, ConfigError> {
        let source = Source(text);
        if text.len() > MAX_FILE {
            return Err(source.error(0, "file exceeds 1 MiB"));
        }
        let settings: Settings = toml::from_str(text).map_err(|error| {
            let position = error.span().map_or(0, |span| span.start);
            source.error(position, "invalid TOML or unsupported setting")
        })?;
        source.limit(&settings.extensions, 64, "extensions")?;
        if settings.extensions.is_empty() {
            return Err(source.error(0, "provide 1 to 64 extensions"));
        }
        let mut config = Config {
            http: Http {
                bind: SocketAddr::from(([127, 0, 0, 1], 8088)),
                tls: settings.https.clone(),
            },
            users: Vec::new(),
            origins: Vec::new(),
            transports: Vec::from([Transport {
                name: "udp".into(),
                protocol: Protocol::Udp,
                bind: settings
                    .sip
                    .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 5060))),
                external_media_address: None,
                tls: None,
                ca_list_file: None,
            }]),
            auth: Vec::new(),
            aors: Vec::new(),
            endpoints: Vec::new(),
            registrations: Vec::new(),
            identify: Vec::new(),
            rtp: Rtp {
                start: 10000,
                end: 20000,
                stun: None,
                turn: None,
                turn_username: None,
                turn_password: None,
            },
            numbers: PhoneRoutes::compile(&settings, &source)?,
        };
        if let Some(ports) = settings.audio_ports {
            let AudioPorts { first, last } = *ports.get_ref();
            if !crate::runtime_validation::valid_rtp_range(first, last) {
                return Err(source.error(
                    ports.span().start,
                    "use an even first port from 1024 and a larger last port",
                ));
            }
            (config.rtp.start, config.rtp.end) = (first, last);
        }
        if let Some(bind) = settings.http {
            if !bind.get_ref().ip().is_loopback() && config.http.tls.is_none() {
                return Err(source.error(
                    bind.span().start,
                    "a non-loopback HTTP address requires HTTPS",
                ));
            }
            config.http.bind = bind.into_inner();
        }
        for origin in settings.origins {
            if !crate::valid_origin(origin.get_ref()) {
                return Err(source.error(
                    origin.span().start,
                    "expected an exact secure or loopback origin",
                ));
            }
            config.origins.push(origin.into_inner());
        }
        let browsers = settings
            .extensions
            .values()
            .filter(|entry| entry.get_ref().webrtc)
            .count();
        if browsers != 0 {
            if settings.sip.is_none()
                && settings.trunks.is_empty()
                && browsers == settings.extensions.len()
            {
                config.transports.clear();
            }
            // A proxy can connect remote browsers to a loopback listener, but their audio needs another address.
            let phones = settings
                .sip
                .map(|bind| bind.ip())
                .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
                .filter(|_| config.http.bind.ip().is_loopback());
            config.transports.push(Transport {
                name: "browser".into(),
                protocol: if config.http.tls.is_some() {
                    Protocol::Wss
                } else {
                    Protocol::Ws
                },
                bind: config.http.bind,
                external_media_address: phones,
                tls: None,
                ca_list_file: None,
            });
        }
        if let Some(account) = settings.management {
            let name = account.username.get_ref();
            if !object_name(name) || settings.applications.contains_key(name) {
                return Err(source.error(
                    account.username.span().start,
                    "use a distinct management name",
                ));
            }
            let password = account.password.get_ref();
            if !(1..=256).contains(&password.len()) || password.chars().any(char::is_control) {
                return Err(
                    source.error(account.password.span().start, "invalid management password")
                );
            }
            config.users.push(crate::ManagementUser {
                name: account.username.into_inner(),
                password: Secret(account.password.into_inner()),
                read_only: account.read_only,
            });
        }
        for (name, phone) in settings.extensions {
            if !number(&name) {
                return Err(source.error(phone.span().start, "expected a numeric extension"));
            }
            let position = phone.span().start;
            let phone = phone.into_inner();
            let (username, position) = match phone.username {
                Some(user) => (user.get_ref().clone(), user.span().start),
                None => (name.clone(), position),
            };
            if !object_name(&username) || config.auth.iter().any(|auth| auth.username == username) {
                return Err(source.error(position, "invalid or duplicate authentication name"));
            }
            let (aor, position) = match phone.aor {
                Some(value) => (value.get_ref().clone(), value.span().start),
                None => (username.clone(), position),
            };
            if !object_name(&aor) || config.aors.iter().any(|entry| entry.name == aor) {
                return Err(source.error(position, "invalid or duplicate registration address"));
            }
            config.add_endpoint(
                &source,
                name,
                username,
                phone.password,
                RegistrationTarget::Phone {
                    aor,
                    webrtc: phone.webrtc,
                },
            )?;
        }
        source.limit(&settings.trunks, crate::MAX_REGISTRATIONS, "trunks")?;
        for (name, trunk) in settings.trunks {
            if !object_name(&name) || number(&name) {
                return Err(source.error(trunk.span().start, "expected a named trunk"));
            }
            let trunk = trunk.into_inner();
            let user = trunk.username.get_ref();
            let aor = if trunk.contact.is_some() {
                format!("trunk.{name}")
            } else {
                user.clone()
            };
            if !crate::registration::valid_contact_user(user)
                || config.auth.iter().any(|auth| &auth.username == user)
                || config.aors.iter().any(|entry| entry.name == aor)
            {
                return Err(source.error(
                    trunk.username.span().start,
                    "invalid or duplicate authentication name",
                ));
            }
            if let Some(contact) = &trunk.contact {
                crate::registration_uri::ContactTarget::parse(contact.get_ref())
                    .and_then(|target| target.for_transport(Protocol::Udp))
                    .map_err(|issue| {
                        source.error(
                            contact.span().start,
                            &format!("invalid trunk contact: {issue}"),
                        )
                    })?;
            } else if let Some(registrar) = &trunk.registrar {
                return Err(source.error(
                    registrar.span().start,
                    "a trunk needs a contact to register with a provider",
                ));
            }
            config.add_endpoint(
                &source,
                name.clone(),
                user.clone(),
                trunk.password,
                RegistrationTarget::Trunk {
                    aor,
                    contact: trunk.contact.map(Spanned::into_inner),
                },
            )?;
            let contact_user = if let Some(contact) = trunk.contact_user {
                if trunk.registrar.is_none()
                    || !crate::registration::valid_contact_user(contact.get_ref())
                {
                    return Err(
                        source.error(contact.span().start, "invalid registration contact user")
                    );
                }
                contact.into_inner()
            } else {
                user.clone()
            };
            match (trunk.registrar, trunk.address) {
                (None, None) => {}
                (Some(value), None) | (None, Some(value)) => {
                    return Err(source.error(value.span().start, "set both registrar and address"))
                }
                (Some(server), Some(address)) => {
                    let server_uri = crate::RegistrarUri::parse(Protocol::Udp, server.get_ref())
                        .map_err(|_| source.error(server.span().start, "invalid registrar"))?;
                    let client_uri =
                        crate::RegistrationAddress::parse(address.get_ref()).map_err(|_| {
                            source.error(address.span().start, "invalid registration address")
                        })?;
                    crate::registration::validate_roles(Protocol::Udp, &server_uri, &client_uri)
                        .map_err(|issue| source.error(address.span().start, issue.reason()))?;
                    config.registrations.push(crate::Registration {
                        name: name.clone(),
                        transport: "udp".into(),
                        outbound_auth: name,
                        server_uri,
                        client_uri,
                        expiration: 3600,
                        contact_user,
                        retry_interval: 60,
                        forbidden_retry_interval: 0,
                        fatal_retry_interval: 0,
                        max_retries: 10,
                        max_random_initial_delay: 0,
                        auth_rejection_permanent: true,
                    });
                }
            }
        }
        config
            .validate_runtime()
            .map_err(|issue| source.error(0, &issue.reason))?;
        Ok(config)
    }
}
