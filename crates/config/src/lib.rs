use std::net::{IpAddr, SocketAddr};
use std::path::Path;
mod digest_algorithms;
mod music_on_hold;
mod numbers;
pub use numbers::{AppPermissions, CallRoute, Delegation, Destination, PhoneRoutes, RingGroup};
mod registration;
mod registration_uri;
mod runtime_validation;
pub use digest_algorithms::{DigestAlgorithm, DigestAlgorithms, InvalidDigestAlgorithms};
pub use music_on_hold::{MusicClassName, MusicDirectory, MusicFilesClass, MusicOnHold};
pub use registration_uri::{RegistrarUri, RegistrationAddress, RegistrationUriError};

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
    pub const DEFAULT_INBOUND_REALM: &str = "rusterisk";

    pub fn inbound_realm(&self) -> &str {
        if self.realm.is_empty() {
            Self::DEFAULT_INBOUND_REALM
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
    numbers: PhoneRoutes,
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
