use std::net::{IpAddr, SocketAddr};
use std::path::Path;
mod dialplan_pattern;
pub use dialplan_pattern::CompiledDialplan;
mod digest_algorithms;
mod expansion;
mod music_on_hold;
mod numbers;
pub use numbers::{AppPermissions, CallRoute, Delegation, Destination, PhoneRoutes, RingGroup};
mod registration;
mod registration_uri;
mod runtime_validation;
mod wait_duration;
pub use digest_algorithms::{DigestAlgorithm, DigestAlgorithms, InvalidDigestAlgorithms};
pub use expansion::{expand_variables, ExpansionError};
pub use music_on_hold::{MusicClassName, MusicDirectory, MusicFilesClass, MusicOnHold};
pub use registration_uri::{RegistrarUri, RegistrationAddress, RegistrationUriError};
pub use wait_duration::{InvalidWaitDuration, WaitDuration};

const FILE: &str = "rusterisk.toml";
const MAX_FILE: usize = 1024 * 1024;
const MAX_SECTIONS: usize = 256;
pub const MAX_TRANSPORTS: usize = 16;
pub const MAX_REGISTRATIONS: usize = 16;

#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError {
    pub file: String,
    pub line: usize,
    pub reason: String,
}

impl ConfigError {
    fn at(file: &str, line: usize, reason: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            line,
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.reason)
    }
}

impl std::error::Error for ConfigError {}

fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-./".contains(&byte))
}

fn parse_flag(value: &str) -> Option<bool> {
    match value {
        "yes" | "true" | "1" => Some(true),
        "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TlsFiles {
    pub certificate: String,
    pub private_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Http {
    pub bind: SocketAddr,
    pub tls: Option<TlsFiles>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagementUser {
    pub name: String,
    pub password: Secret,
    pub read_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Udp,
    Tcp,
    Tls,
    Ws,
    Wss,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transport {
    pub name: String,
    pub protocol: Protocol,
    pub bind: SocketAddr,
    pub external_media_address: Option<IpAddr>,
    pub tls: Option<TlsFiles>,
    pub ca_list_file: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Auth {
    pub name: String,
    pub username: String,
    pub password: Secret,
    pub realm: String,
    pub supported_algorithms_uas: DigestAlgorithms,
}

impl Auth {
    pub fn inbound_realm(&self) -> &str {
        if self.realm.is_empty() {
            "asterisk"
        } else {
            &self.realm
        }
    }

    pub fn matches_outbound_realm(&self, realm: &str) -> bool {
        self.realm.is_empty() || self.realm == "*" || self.realm == realm
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aor {
    pub name: String,
    pub max_contacts: u16,
    pub remove_existing: bool,
    pub contact: Option<String>,
    pub minimum_expiration: u32,
    pub default_expiration: u32,
    pub maximum_expiration: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub name: String,
    pub transport: String,
    pub auth: String,
    pub outbound_auth: Vec<String>,
    pub aors: Vec<String>,
    pub context: String,
    pub allow_transfer: bool,
    pub refer_blind_progress: bool,
    pub codecs: Vec<Codec>,
    pub webrtc: bool,
    pub dtmf: Dtmf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Pcmu,
    Pcma,
    Opus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dtmf {
    Rfc4733,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    pub name: String,
    pub transport: String,
    pub outbound_auth: String,
    pub server_uri: RegistrarUri,
    pub client_uri: RegistrationAddress,
    pub expiration: u32,
    pub contact_user: String,
    pub retry_interval: u32,
    pub forbidden_retry_interval: u32,
    pub fatal_retry_interval: u32,
    pub max_retries: u32,
    pub max_random_initial_delay: u32,
    pub auth_rejection_permanent: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identify {
    pub endpoint: String,
    pub address: IpAddr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rtp {
    pub start: u16,
    pub end: u16,
    pub stun: Option<String>,
    pub turn: Option<String>,
    pub turn_username: Option<String>,
    pub turn_password: Option<Secret>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub http: Http,
    pub users: Vec<ManagementUser>,
    pub origins: Vec<String>,
    pub transports: Vec<Transport>,
    pub auth: Vec<Auth>,
    pub aors: Vec<Aor>,
    pub endpoints: Vec<Endpoint>,
    pub registrations: Vec<Registration>,
    pub identify: Vec<Identify>,
    pub rtp: Rtp,
    pub dialplan: Dialplan,
    numbers: Option<PhoneRoutes>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reload {
    Apply,
    RestartRequired,
}

impl Config {
    pub fn load(directory: &Path) -> Result<Self, ConfigError> {
        Self::from_toml(&read(directory, FILE)?)
    }

    fn validate_references(&self) -> Result<(), ConfigError> {
        for endpoint in &self.endpoints {
            if !self
                .transports
                .iter()
                .any(|value| value.name == endpoint.transport)
                || !self.auth.iter().any(|value| value.name == endpoint.auth)
                || endpoint.outbound_auth.len() > 8
                || endpoint
                    .outbound_auth
                    .iter()
                    .any(|name| !self.auth.iter().any(|value| &value.name == name))
                || endpoint
                    .aors
                    .iter()
                    .any(|name| !self.aors.iter().any(|value| &value.name == name))
            {
                return Err(ConfigError::at(
                    FILE,
                    1,
                    format!("unresolved reference in endpoint {}", endpoint.name),
                ));
            }
        }
        for registration in &self.registrations {
            if !self
                .transports
                .iter()
                .any(|value| value.name == registration.transport)
                || !self
                    .auth
                    .iter()
                    .any(|value| value.name == registration.outbound_auth)
            {
                return Err(ConfigError::at(
                    FILE,
                    1,
                    "unresolved registration reference",
                ));
            }
        }
        for identify in &self.identify {
            if !self
                .endpoints
                .iter()
                .any(|value| value.name == identify.endpoint)
            {
                return Err(ConfigError::at(FILE, 1, "unresolved identify endpoint"));
            }
        }
        Ok(())
    }

    pub fn reload(&self, replacement: &Self) -> Reload {
        if self.http_enabled() != replacement.http_enabled()
            || self.numbers.is_some() != replacement.numbers.is_some()
            || self.http.bind != replacement.http.bind
            || self.http.tls.is_some() != replacement.http.tls.is_some()
            || self.transports.len() != replacement.transports.len()
            || self
                .transports
                .iter()
                .zip(&replacement.transports)
                .any(|(current, replacement)| {
                    current.name != replacement.name
                        || current.protocol != replacement.protocol
                        || current.bind != replacement.bind
                })
            || self.rtp.start != replacement.rtp.start
            || self.rtp.end != replacement.rtp.end
        {
            Reload::RestartRequired
        } else {
            Reload::Apply
        }
    }
}

fn read(directory: &Path, file: &str) -> Result<String, ConfigError> {
    use std::io::Read;
    let path = directory.join(file);
    let error = |issue: std::io::Error| ConfigError::at(file, 0, issue.to_string());
    let regular = |metadata: std::fs::Metadata| {
        if !metadata.is_file() {
            Err(ConfigError::at(
                file,
                0,
                "configuration input must be a regular file",
            ))
        } else if metadata.len() > MAX_FILE as u64 {
            Err(ConfigError::at(file, 0, "file exceeds 1 MiB"))
        } else {
            Ok(())
        }
    };
    regular(std::fs::metadata(&path).map_err(error)?)?;
    let mut options = std::fs::File::options();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let input = options.open(path).map_err(error)?;
    regular(input.metadata().map_err(error)?)?;
    let mut source = String::new();
    input
        .take(MAX_FILE as u64 + 1)
        .read_to_string(&mut source)
        .map_err(error)?;
    if source.len() > MAX_FILE {
        return Err(ConfigError::at(file, 0, "file exceeds 1 MiB"));
    }
    Ok(source)
}

fn valid_origin(origin: &str) -> bool {
    if origin.len() > 256 || origin.contains('*') {
        return false;
    }
    let Ok(url) = url::Url::parse(origin) else {
        return false;
    };
    let loopback = match url.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain(_)) | None => false,
    };
    (url.scheme() == "https" || (url.scheme() == "http" && loopback))
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.origin().ascii_serialization() == origin
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dialplan {
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub context: String,
    pub extension: String,
    pub priority: u16,
    pub application: Application,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Application {
    NoOp(String),
    Set {
        variable: String,
        value: String,
    },
    Answer,
    Dial {
        destinations: Vec<String>,
        timeout: Option<u16>,
    },
    Stasis {
        application: String,
        arguments: Vec<String>,
    },
    Playback(String),
    Wait(WaitDuration),
    Goto {
        context: Option<String>,
        extension: Option<String>,
        priority: u16,
    },
    Hangup,
}

impl Dialplan {
    pub fn parse(source: &str) -> Result<Self, ConfigError> {
        Self::parse_steps(source, |error, _, _, _, _| Err(error))
    }

    fn parse_steps(
        source: &str,
        mut unsupported: impl FnMut(ConfigError, &str, &str, u16, &str) -> Result<(), ConfigError>,
    ) -> Result<Self, ConfigError> {
        let file = "extensions.conf";
        if source.len() > MAX_FILE {
            return Err(ConfigError::at(file, 1, "file exceeds 1 MiB"));
        }
        let mut context = String::new();
        let mut extension = String::new();
        let mut priority = 0u16;
        let mut steps = Vec::new();
        let mut rejected = 0;
        for (index, raw) in source.lines().enumerate() {
            let line = raw.split(';').next().unwrap_or("").trim();
            let error = |reason: &str| ConfigError::at(file, index + 1, reason);
            if line.is_empty() {
                continue;
            }
            if line.len() > 4096 || steps.len() + rejected >= 4096 {
                return Err(error("dialplan capacity exceeded"));
            }
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|value| value.strip_suffix(']'))
            {
                if !valid_name(name) {
                    return Err(error("invalid context"));
                }
                context = name.into();
                extension.clear();
                priority = 0;
                continue;
            }
            if context.is_empty() {
                return Err(error("instruction outside a context"));
            }
            if context == "general" {
                let (key, value) = line
                    .split_once('=')
                    .ok_or_else(|| error("expected option=value"))?;
                match (key.trim(), parse_flag(value.trim())) {
                    ("static", Some(_)) | ("writeprotect", Some(true)) => continue,
                    ("writeprotect", Some(false)) => {
                        return Err(error("saving the dialplan is unsupported"))
                    }
                    ("static" | "writeprotect", None) => {
                        return Err(error("option must be yes or no"))
                    }
                    _ => return Err(error("unsupported general dialplan option")),
                }
            }
            let (key, value) = line
                .split_once("=>")
                .ok_or_else(|| error("expected exten => or same =>"))?;
            let value = match key.trim() {
                "exten" => {
                    let (name, tail) = value
                        .split_once(',')
                        .ok_or_else(|| error("missing extension priority"))?;
                    extension = name.trim().into();
                    if !dialplan_pattern::valid(&extension) {
                        return Err(error("invalid extension pattern"));
                    }
                    priority = 0;
                    tail
                }
                "same" if !extension.is_empty() => value,
                _ => return Err(error("unsupported dialplan directive")),
            };
            let (rank, invocation) = value
                .split_once(',')
                .ok_or_else(|| error("missing application"))?;
            priority = if rank.trim() == "n" {
                priority
                    .checked_add(1)
                    .ok_or_else(|| error("priority overflow"))?
            } else {
                rank.trim().parse().map_err(|_| error("invalid priority"))?
            };
            if priority == 0 {
                return Err(error("priority starts at 1"));
            }
            let invocation = invocation.trim();
            let (name, arguments) = invocation
                .split_once('(')
                .ok_or_else(|| error("application parentheses are required"))?;
            let arguments = arguments
                .strip_suffix(')')
                .ok_or_else(|| error("unclosed application"))?;
            let application = match Application::parse(name, arguments, index + 1) {
                Ok(application) => application,
                Err(issue) => {
                    unsupported(issue, &context, &extension, priority, name)?;
                    rejected += 1;
                    continue;
                }
            };
            if steps.iter().any(|step: &Step| {
                step.context == context && step.extension == extension && step.priority == priority
            }) {
                return Err(error("duplicate dialplan priority"));
            }
            steps.push(Step {
                context: context.clone(),
                extension: extension.clone(),
                priority,
                application,
            });
        }
        Ok(Self { steps })
    }
}

impl Application {
    fn parse(name: &str, arguments: &str, line: usize) -> Result<Self, ConfigError> {
        let error = |reason: &str| ConfigError::at("extensions.conf", line, reason);
        validate_expansion(arguments).map_err(error)?;
        Ok(match name.to_ascii_lowercase().as_str() {
            "noop" => Self::NoOp(arguments.into()),
            "set" => {
                let (variable, value) = arguments
                    .split_once('=')
                    .ok_or_else(|| error("Set requires a variable and value"))?;
                if !valid_variable_expression(variable) {
                    return Err(error("invalid Set variable"));
                }
                Self::Set {
                    variable: variable.into(),
                    value: value.into(),
                }
            }
            "answer" if arguments.is_empty() => Self::Answer,
            "hangup" if arguments.is_empty() => Self::Hangup,
            "playback" if valid_name(arguments) => Self::Playback(arguments.into()),
            "wait" => Self::Wait(
                WaitDuration::parse(arguments).map_err(|reason| error(&reason.to_string()))?,
            ),
            "stasis" => {
                let mut parts = arguments.split(',');
                let name = parts.next().unwrap_or("");
                if !valid_name(name) {
                    return Err(error("invalid Stasis application"));
                }
                Self::Stasis {
                    application: name.into(),
                    arguments: parts.map(String::from).collect(),
                }
            }
            "dial" => {
                let mut parts = arguments.split(',');
                let destinations: Vec<String> = parts
                    .next()
                    .unwrap_or("")
                    .split('&')
                    .map(String::from)
                    .collect();
                if !runtime_validation::valid_dial_destinations(&destinations) {
                    return Err(error("Dial requires PJSIP destinations"));
                }
                let timeout = parts
                    .next()
                    .filter(|value| !value.is_empty())
                    .map(str::parse)
                    .transpose()
                    .map_err(|_| error("invalid Dial timeout"))?;
                if timeout == Some(0) || parts.next().is_some() {
                    return Err(error("unsupported Dial arguments"));
                }
                Self::Dial {
                    destinations,
                    timeout,
                }
            }
            "goto" => {
                let parts: Vec<&str> = arguments.split(',').collect();
                let (context, extension, rank) = match parts.as_slice() {
                    [rank] => (None, None, *rank),
                    [extension, rank] => (None, Some((*extension).into()), *rank),
                    [context, extension, rank] => {
                        (Some((*context).into()), Some((*extension).into()), *rank)
                    }
                    _ => return Err(error("invalid Goto arguments")),
                };
                Self::Goto {
                    context,
                    extension,
                    priority: rank
                        .parse()
                        .map_err(|_| error("Goto requires a numeric priority"))?,
                }
            }
            _ => return Err(error("unsupported application or arguments")),
        })
    }
}

fn valid_variable_expression(name: &str) -> bool {
    valid_name(name) || matches!(name, "CALLERID(num)" | "CALLERID(name)" | "CALLERID(all)")
}

fn validate_expansion(mut value: &str) -> Result<(), &'static str> {
    while let Some((_, tail)) = value.split_once("${") {
        let (name, rest) = tail.split_once('}').ok_or("unclosed variable expansion")?;
        if !valid_variable_expression(name) {
            return Err("unsupported variable expression");
        }
        value = rest;
    }
    Ok(())
}
