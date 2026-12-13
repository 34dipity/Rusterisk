use crate::{OracleError, MAX_INPUT};
use rusterisk_config::{Config, Reload};

pub fn settings(bytes: &[u8]) -> Result<usize, OracleError> {
    if bytes.len() > MAX_INPUT {
        return Err(OracleError::InputCapacity);
    }
    let Ok(source) = std::str::from_utf8(bytes) else {
        return Ok(0);
    };
    let Ok(config) = Config::from_toml(source) else {
        return Ok(0);
    };
    let decorated = format!("{source}\n# fuzz\n");
    if Config::from_toml(&decorated).as_ref() != Ok(&config)
        || config.reload(&config) != Reload::Apply
        || config.validate_runtime().is_err()
    {
        return Err(OracleError::SettingsChanged);
    }
    Ok(1)
}
