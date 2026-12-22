use rsipstack::sip::{Header, Request};

pub(super) enum Rejection {
    Malformed,
    Unsupported,
    OfferRequired,
}

impl Rejection {
    pub(super) fn reply(self) -> (u16, &'static str, &'static str) {
        match self {
            Self::Malformed => (400, "Bad Request", ""),
            Self::Unsupported => (415, "Unsupported Media Type", "Accept: application/sdp\r\n"),
            Self::OfferRequired => (488, "Not Acceptable Here", ""),
        }
    }
}

fn names(header: &Header, expected: &str) -> bool {
    let kind = header.value().split(';').next().unwrap_or("").trim();
    kind.eq_ignore_ascii_case(expected)
}

/// Accepts one SDP body, which `RFC 3261` section 20.11 treats as a session by default.
fn validate<'a>(headers: impl Iterator<Item = &'a Header>, body: &[u8]) -> Result<(), Rejection> {
    if body.is_empty() {
        return Err(Rejection::OfferRequired);
    }
    let mut sdp = None;
    let mut session = None;
    for header in headers {
        let name = header.name();
        let repeated =
            if name.eq_ignore_ascii_case("Content-Type") || name.eq_ignore_ascii_case("c") {
                sdp.replace(names(header, "application/sdp"))
            } else if name.eq_ignore_ascii_case("Content-Disposition") {
                session.replace(names(header, "session"))
            } else {
                None
            };
        if repeated.is_some() {
            return Err(Rejection::Malformed);
        }
    }
    if sdp.ok_or(Rejection::Malformed)? && session.unwrap_or(true) {
        Ok(())
    } else {
        Err(Rejection::Unsupported)
    }
}

pub(super) fn rejection(request: &Request) -> Option<(u16, &'static str, &'static str)> {
    validate(request.headers.iter(), &request.body)
        .err()
        .map(Rejection::reply)
}
