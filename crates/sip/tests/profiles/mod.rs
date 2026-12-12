use rusterisk_config::{Codec, Config, ConfigError};

pub fn phone(
    name: &str,
    credential: &str,
    address: &str,
    username: &str,
    password: &str,
) -> Result<Config, ConfigError> {
    let mut config = Config::from_toml(&format!("[extensions.101]\npassword = {password:?}\n"))?;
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
