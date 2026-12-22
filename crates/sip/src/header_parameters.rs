pub(super) enum ParameterError {
    Invalid,
    Capacity,
}

pub(super) fn visit<'a, E: From<ParameterError>>(
    source: &'a str,
    mut visit: impl FnMut(&'a str, Option<&'a str>) -> Result<(), E>,
) -> Result<(), E> {
    if source.is_empty() {
        return Ok(());
    }
    let mut quoted = false;
    let mut escaped = false;
    let mut start = 0;
    let mut count = 0;
    for (index, byte) in source.bytes().enumerate().chain([(source.len(), b';')]) {
        if byte.is_ascii_control() && byte != b'\t' {
            return Err(ParameterError::Invalid.into());
        }
        if escaped {
            escaped = false;
        } else if quoted && byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            quoted = !quoted;
        } else if !quoted && byte == b';' {
            if count >= 32 {
                return Err(ParameterError::Capacity.into());
            }
            let entry = source[start..index].trim_matches([' ', '\t']);
            let (name, value) = entry
                .split_once('=')
                .map_or((entry, None), |(name, value)| {
                    (
                        name.trim_matches([' ', '\t']),
                        Some(value.trim_matches([' ', '\t'])),
                    )
                });
            if name.is_empty() || !name.bytes().all(token) {
                return Err(ParameterError::Invalid.into());
            }
            visit(name, value)?;
            if let Some(value) = value {
                if value.starts_with('"') {
                    let mut escaped = false;
                    let mut end = None;
                    for (index, byte) in value.bytes().enumerate().skip(1) {
                        if escaped {
                            escaped = false;
                        } else if byte == b'\\' {
                            escaped = true;
                        } else if byte == b'"' {
                            end = Some(index + 1);
                            break;
                        }
                    }
                    if end != Some(value.len()) {
                        return Err(ParameterError::Invalid.into());
                    }
                } else if value.is_empty()
                    || !value
                        .bytes()
                        .all(|byte| token(byte) || b"[]:".contains(&byte))
                {
                    return Err(ParameterError::Invalid.into());
                }
            }
            count += 1;
            start = index + 1;
        }
    }
    if quoted || escaped {
        return Err(ParameterError::Invalid.into());
    }
    Ok(())
}

fn token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-.!%*_+`'~".contains(&byte)
}
