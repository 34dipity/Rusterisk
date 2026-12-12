use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
};

pub struct ServerRuntimeConfig {
    text: String,
}

fn bind(
    path: &'static str,
    http: SocketAddr,
    sip: SocketAddr,
    mut read: impl FnMut(&str) -> io::Result<Vec<u8>>,
) -> io::Result<ServerRuntimeConfig> {
    let bytes = read(path)?;
    if bytes.is_empty()
        || bytes.len() > 65_536
        || bytes
            .iter()
            .any(|byte| byte.is_ascii_control() && !matches!(byte, b'\r' | b'\n' | b'\t'))
    {
        return Err(io::Error::other(
            "runtime configuration requires bounded sample text",
        ));
    }
    let source = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
    let trial = if path == "config/rusterisk.toml" {
        r#"[applications.trial]
password = "trial-password"
originate_from = ["101"]
destinations = ["102"]
"#
    } else {
        ""
    };
    let text = format!(
        r#"http = "{http}"
sip = "{sip}"

[management]
username = "api"
password = "change-at-install"

{trial}
{source}"#
    );
    let config = rusterisk_config::Config::from_toml(&text).map_err(io::Error::other)?;
    if config.transports.len() != 1 || config.transports[0].bind != sip || config.http.bind != http
    {
        return Err(io::Error::other("server listener sample profile changed"));
    }
    Ok(ServerRuntimeConfig { text })
}

impl ServerRuntimeConfig {
    pub fn for_registration_comparison(
        http: SocketAddr,
        sip_port: u16,
        read: impl FnMut(&str) -> io::Result<Vec<u8>>,
    ) -> io::Result<Self> {
        if http.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST) || http.port() == 0 || sip_port == 0 {
            return Err(io::Error::other(
                "registration comparison requires loopback HTTP and nonzero listener ports",
            ));
        }
        bind(
            "tests/interop/sipp/rusterisk.toml",
            http,
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, sip_port)),
            read,
        )
    }

    pub fn capture(
        http: SocketAddr,
        sip: SocketAddr,
        read: impl FnMut(&str) -> io::Result<Vec<u8>>,
    ) -> io::Result<Self> {
        if [http, sip]
            .iter()
            .any(|address| address.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST) || address.port() == 0)
        {
            return Err(io::Error::other(
                "runtime samples require bound IPv4 loopback ports",
            ));
        }
        bind("config/rusterisk.toml", http, sip, read)
    }

    pub fn files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        std::iter::once(("config/rusterisk.toml", self.text.as_bytes()))
    }
}
