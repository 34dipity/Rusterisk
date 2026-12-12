use rusterisk_config::{Codec, Config, ConfigError};

pub fn phone(
    name: &str,
    credential: &str,
    address: &str,
    username: &str,
    password: &str,
) -> Result<Config, ConfigError> {
    let mut config = Config::from_toml(&format!("[extensions.101]\npassword = '{password}'\n"))?;
    let auth = &mut config.auth[0];
    auth.name = credential.into();
    auth.username = username.into();
    auth.realm.clear();
    let aor = &mut config.aors[0];
    aor.name = address.into();
    aor.max_contacts = 0;
    aor.remove_existing = false;
    let endpoint = &mut config.endpoints[0];
    endpoint.name = name.into();
    endpoint.auth = credential.into();
    endpoint.aors = vec![address.into()];
    endpoint.context = "default".into();
    endpoint.codecs = vec![Codec::Pcmu];
    Ok(config)
}

pub fn transport(config: &mut Config, name: &str, protocol: rusterisk_config::Protocol) {
    use rusterisk_config::{Protocol, TlsFiles};
    let files = || TlsFiles {
        certificate: "certificate.pem".into(),
        private_key: "private-key.pem".into(),
    };
    let profile = &mut config.transports[0];
    profile.name = name.into();
    profile.protocol = protocol;
    profile.tls = (protocol == Protocol::Tls).then(files);
    if matches!(protocol, Protocol::Ws | Protocol::Wss) {
        config.http.tls = (protocol == Protocol::Wss).then(files);
        if protocol == Protocol::Wss {
            config.http.bind.set_port(8089);
        }
        profile.bind = config.http.bind;
    }
    config.endpoints[0].transport = name.into();
}

pub fn outbound(
    config: &mut Config,
    username: &str,
    password: &str,
    realm: &str,
) -> Result<(), ConfigError> {
    let mut remote = phone("peer", "remote", "peer", username, password)?
        .auth
        .remove(0);
    remote.realm = realm.into();
    config.endpoints[0].outbound_auth.push(remote.name.clone());
    config.auth.push(remote);
    Ok(())
}
