use crate::{DtmfFormat, SipError};
use rusterisk_config::Codec;
use std::collections::BTreeMap;

pub(super) struct AudioFormats<'a> {
    pub port: &'a str,
    pub protocol: &'a str,
    pub speech: Vec<(u8, Codec)>,
    pub telephone: Vec<DtmfFormat>,
}

fn codec(payload: u8, mapping: Option<&str>) -> Option<Codec> {
    match mapping {
        None => match payload {
            0 => Some(Codec::Pcmu),
            8 => Some(Codec::Pcma),
            _ => None,
        },
        Some(name) => match name.to_ascii_lowercase().as_str() {
            "pcmu/8000" | "pcmu/8000/1" => Some(Codec::Pcmu),
            "pcma/8000" | "pcma/8000/1" => Some(Codec::Pcma),
            "opus/48000/2" => Some(Codec::Opus),
            _ => None,
        },
    }
}

impl<'a> AudioFormats<'a> {
    pub(super) fn parse(source: &'a str) -> Result<Self, SipError> {
        if source.len() > crate::MAX_MESSAGE {
            return Err(SipError::Capacity);
        }
        let mut media_line = None;
        let mut mappings = BTreeMap::new();
        let mut parameters = BTreeMap::new();
        for line in source.lines().map(str::trim) {
            if let Some(media) = line.strip_prefix("m=") {
                if media_line.is_some() {
                    return Err(SipError::Unsupported);
                }
                let parts: Vec<&str> = media.split_whitespace().take(20).collect();
                let ["audio", port, protocol, formats @ ..] = parts.as_slice() else {
                    return Err(SipError::Unsupported);
                };
                if formats.is_empty() || formats.len() > 16 {
                    return Err(SipError::InvalidPacket);
                }
                let mut values = Vec::with_capacity(16);
                for format in formats {
                    let payload = format.parse::<u8>().map_err(|_| SipError::InvalidPacket)?;
                    if payload > 127 {
                        return Err(SipError::InvalidPacket);
                    }
                    values.push(payload);
                }
                media_line = Some((*port, *protocol, values));
            } else if let Some(value) = line.strip_prefix("a=rtpmap:") {
                let (payload, encoding) = value.split_once(' ').ok_or(SipError::InvalidPacket)?;
                let payload = payload.parse::<u8>().map_err(|_| SipError::InvalidPacket)?;
                if media_line.is_none()
                    || payload > 127
                    || mappings.insert(payload, encoding).is_some()
                {
                    return Err(SipError::InvalidPacket);
                }
            } else if let Some(value) = line.strip_prefix("a=fmtp:") {
                let (payload, value) = value.split_once(' ').ok_or(SipError::InvalidPacket)?;
                let payload = payload.parse::<u8>().map_err(|_| SipError::InvalidPacket)?;
                if media_line.is_none()
                    || payload > 127
                    || parameters.insert(payload, value).is_some()
                {
                    return Err(SipError::InvalidPacket);
                }
            }
        }
        let (port, protocol, payloads) = media_line.ok_or(SipError::InvalidPacket)?;
        let speech = payloads
            .iter()
            .filter_map(|&payload| {
                codec(payload, mappings.get(&payload).copied()).map(|codec| (payload, codec))
            })
            .collect();
        let mut telephone = Vec::with_capacity(16);
        for (payload, encoding) in mappings {
            if !payloads.contains(&payload) {
                continue;
            }
            let rate = match encoding.to_ascii_lowercase().as_str() {
                "telephone-event/8000" => 8000,
                "telephone-event/48000" => 48000,
                _ => continue,
            };
            let mut format = DtmfFormat::new(payload, rate)?;
            if let Some(value) = parameters.get(&payload) {
                format = format.with_parameters(value)?;
            }
            if format.events() != 0 {
                telephone.push(format);
            }
        }
        Ok(Self {
            port,
            protocol,
            speech,
            telephone,
        })
    }
}
