use crate::{
    Direction, DtlsSetup, ReachableAddress, Session, SessionSecurity, SipError, WebRtcDescription,
};
use rusterisk_core::PeerMediaDirection;

impl From<Direction> for PeerMediaDirection {
    fn from(direction: Direction) -> Self {
        match direction {
            Direction::SendRecv => Self::SendReceive,
            Direction::SendOnly => Self::SendOnly,
            Direction::RecvOnly => Self::ReceiveOnly,
            Direction::Inactive => Self::Inactive,
        }
    }
}

impl From<PeerMediaDirection> for Direction {
    fn from(direction: PeerMediaDirection) -> Self {
        match direction {
            PeerMediaDirection::SendReceive => Self::SendRecv,
            PeerMediaDirection::SendOnly => Self::SendOnly,
            PeerMediaDirection::ReceiveOnly => Self::RecvOnly,
            PeerMediaDirection::Inactive => Self::Inactive,
        }
    }
}

impl Direction {
    pub(super) fn allows_answer(self, answer: Self) -> bool {
        PeerMediaDirection::from(self).allows_answer(answer.into())
    }

    pub(super) fn reciprocal(self) -> Self {
        PeerMediaDirection::from(self).reciprocal().into()
    }

    pub(super) fn limited_by(self, limit: PeerMediaDirection) -> Self {
        PeerMediaDirection::from(self).intersection(limit).into()
    }

    pub(super) fn answer_attribute(self) -> &'static str {
        self.reciprocal().attribute()
    }

    fn attribute(self) -> &'static str {
        match self {
            Self::SendRecv => "a=sendrecv\r\n",
            Self::SendOnly => "a=sendonly\r\n",
            Self::RecvOnly => "a=recvonly\r\n",
            Self::Inactive => "a=inactive\r\n",
        }
    }

    fn property(line: &str) -> Option<Self> {
        match line {
            "a=sendrecv" => Some(Self::SendRecv),
            "a=sendonly" => Some(Self::SendOnly),
            "a=recvonly" => Some(Self::RecvOnly),
            "a=inactive" => Some(Self::Inactive),
            _ => None,
        }
    }

    pub(super) fn from_description(source: &str) -> Result<Self, SipError> {
        let (mut session, mut media) = (None, None);
        let mut in_media = false;
        for line in source.lines().map(str::trim) {
            if line.starts_with("m=") {
                in_media = true;
            } else if let Some(direction) = Self::parse_attribute(line)? {
                let slot = if in_media { &mut media } else { &mut session };
                if slot.replace(direction).is_some() {
                    return Err(SipError::InvalidPacket);
                }
            }
        }
        Ok(media.or(session).unwrap_or(Self::SendRecv))
    }

    fn parse_attribute(line: &str) -> Result<Option<Self>, SipError> {
        if let Some((name, _)) = line.split_once(':') {
            if Self::property(name).is_some() {
                return Err(SipError::InvalidPacket);
            }
            return Ok(None);
        }
        Ok(Self::property(line))
    }
}

impl WebRtcDescription {
    pub fn lines_with_media_direction(&self) -> Result<impl Iterator<Item = &str>, SipError> {
        let direction = Direction::from_description(self.as_str())?;
        Ok(self
            .as_str()
            .lines()
            .filter(|line| Direction::property(line.trim()).is_none())
            .chain(std::iter::once(direction.attribute().trim_end())))
    }
}

fn origin(source: &str) -> Result<([&str; 5], u64), SipError> {
    let mut origins = source.lines().filter_map(|line| line.strip_prefix("o="));
    let line = origins.next().ok_or(SipError::InvalidPacket)?;
    if origins.next().is_some() {
        return Err(SipError::InvalidPacket);
    }
    let fields: Vec<&str> = line.split_whitespace().take(7).collect();
    let [user, id, version, network, family, address] = fields.as_slice() else {
        return Err(SipError::InvalidPacket);
    };
    id.parse::<i64>()
        .ok()
        .filter(|id| *id >= 0)
        .ok_or(SipError::InvalidPacket)?;
    let version = version
        .parse::<i64>()
        .ok()
        .filter(|version| *version >= 0)
        .ok_or(SipError::InvalidPacket)?;
    Ok(([*user, *id, *network, *family, *address], version as u64))
}

fn unchanged(line: &&str, webrtc: bool) -> bool {
    !line.starts_with("o=")
        && !(webrtc && line.starts_with("a=setup:"))
        && Direction::property(line.trim()).is_none()
}

fn compatible(local: DtlsSetup, peer: DtlsSetup) -> bool {
    matches!(
        (local, peer),
        (DtlsSetup::Active, DtlsSetup::ActPass | DtlsSetup::Passive)
            | (DtlsSetup::Passive, DtlsSetup::ActPass | DtlsSetup::Active)
    )
}

pub(super) fn establish(
    local: &SessionSecurity,
    peer: &SessionSecurity,
) -> Result<SessionSecurity, SipError> {
    match (local, peer) {
        (SessionSecurity::Rtp, SessionSecurity::Rtp) => Ok(SessionSecurity::Rtp),
        (SessionSecurity::WebRtc(local), SessionSecurity::WebRtc(peer)) => {
            let role = match local.setup() {
                DtlsSetup::ActPass => match peer.setup() {
                    DtlsSetup::Active => "passive",
                    DtlsSetup::Passive => "active",
                    DtlsSetup::ActPass => return Err(SipError::Unsupported),
                },
                DtlsSetup::Active | DtlsSetup::Passive => {
                    if !compatible(local.setup(), peer.setup()) {
                        return Err(SipError::Unsupported);
                    }
                    match local.setup() {
                        DtlsSetup::Active => "active",
                        DtlsSetup::Passive => "passive",
                        DtlsSetup::ActPass => return Err(SipError::Unsupported),
                    }
                }
            };
            let mut source = String::with_capacity(local.as_str().len());
            for line in local.as_str().lines() {
                if line.starts_with("a=tls-id:") && peer.tls_id().is_none() {
                    continue;
                }
                if line.starts_with("a=setup:") {
                    source.push_str(&format!("a=setup:{role}\r\n"));
                } else {
                    source.push_str(line);
                    source.push_str("\r\n");
                }
            }
            Ok(SessionSecurity::WebRtc(WebRtcDescription::parse(&source)?))
        }
        (SessionSecurity::Rtp, SessionSecurity::WebRtc(_))
        | (SessionSecurity::WebRtc(_), SessionSecurity::Rtp) => Err(SipError::Unsupported),
    }
}

pub(super) fn version(local: &SessionSecurity, fallback: u64) -> Result<u64, SipError> {
    match local {
        SessionSecurity::Rtp => Ok(fallback),
        SessionSecurity::WebRtc(description) => {
            origin(description.as_str()).map(|(_, version)| version)
        }
    }
}

pub(super) fn update(
    previous: &[u8],
    offered: &[u8],
    session: &Session,
    local: &SessionSecurity,
    direction_limit: PeerMediaDirection,
) -> Result<Session, SipError> {
    let previous = std::str::from_utf8(previous)?;
    let offered = std::str::from_utf8(offered)?;
    let mut updated = Session::parse(offered, &[session.codec])?;
    let webrtc = match (local, &updated.security) {
        (SessionSecurity::Rtp, SessionSecurity::Rtp) => false,
        (SessionSecurity::WebRtc(local), SessionSecurity::WebRtc(peer)) => {
            if !compatible(local.setup(), peer.setup()) {
                return Err(SipError::Unsupported);
            }
            true
        }
        (SessionSecurity::Rtp, SessionSecurity::WebRtc(_))
        | (SessionSecurity::WebRtc(_), SessionSecurity::Rtp) => return Err(SipError::Unsupported),
    };
    let (old_identity, old_version) = origin(previous)?;
    let (identity, version) = origin(offered)?;
    if identity != old_identity
        || (version == old_version && previous != offered)
        || (version != old_version && old_version.checked_add(1) != Some(version))
        || !previous
            .lines()
            .filter(|line| unchanged(line, webrtc))
            .eq(offered.lines().filter(|line| unchanged(line, webrtc)))
        || updated.remote != session.remote
        || updated.codec != session.codec
    {
        return Err(SipError::Unsupported);
    }
    updated.payload_type = session.payload_type;
    updated.telephone = session.telephone;
    updated.direction = updated.direction.limited_by(direction_limit);
    Ok(updated)
}

pub(super) fn answer(
    session: &Session,
    local: &SessionSecurity,
    address: ReachableAddress,
    session_id: u64,
    version: u64,
) -> Result<String, SipError> {
    let description = match local {
        SessionSecurity::Rtp => return session.answer_with_version(address, session_id, version),
        SessionSecurity::WebRtc(description) => description,
    };
    let ([user, id, network, family, host], original) = origin(description.as_str())?;
    if version == original {
        // RFC 3264 section 8 requires the entire description to match a reused version.
        return Ok(description.as_str().to_owned());
    }
    let mut source = String::with_capacity(description.as_str().len());
    for line in description.as_str().lines() {
        if line.starts_with("o=") {
            source.push_str(&format!(
                "o={user} {id} {version} {network} {family} {host}\r\n"
            ));
        } else if Direction::property(line.trim()).is_none() {
            source.push_str(line);
            source.push_str("\r\n");
        }
    }
    source.push_str(session.direction.answer_attribute());
    WebRtcDescription::parse(&source)?;
    Ok(source)
}
