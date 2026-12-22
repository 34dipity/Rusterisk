use crate::header_parameters::{visit, ParameterError};
use rsipstack::sip::{Header, Request, Response};

enum Rejection {
    Malformed,
    Unsupported,
    OfferRequired,
}

impl From<ParameterError> for Rejection {
    fn from(_: ParameterError) -> Self {
        Self::Malformed
    }
}

impl Rejection {
    fn reply(self) -> (u16, &'static str, &'static str) {
        match self {
            Self::Malformed => (400, "Bad Request", ""),
            Self::Unsupported => (
                415,
                "Unsupported Media Type",
                "Accept: application/sdp\r\nAccept-Encoding: identity\r\n",
            ),
            Self::OfferRequired => (488, "Not Acceptable Here", ""),
        }
    }
}

fn disposition(value: &str) -> Result<(bool, bool), Rejection> {
    let (kind, parameters) = value.split_once(';').unwrap_or((value, ""));
    let mut optional = None;
    visit(parameters, |name, value| {
        if name.eq_ignore_ascii_case("handling") {
            let value = value.ok_or(Rejection::Malformed)?;
            if optional
                .replace(value.eq_ignore_ascii_case("optional"))
                .is_some()
            {
                return Err(Rejection::Malformed);
            }
        }
        Ok(())
    })?;
    Ok((
        kind.trim().eq_ignore_ascii_case("session"),
        optional.unwrap_or(false),
    ))
}

/// Accepts one SDP body, which `RFC 3261` section 20.11 treats as a session by default.
fn validate<'a>(headers: impl Iterator<Item = &'a Header>, body: &[u8]) -> Result<(), Rejection> {
    if body.is_empty() {
        return Err(Rejection::OfferRequired);
    }
    let mut sdp = None;
    let mut usage = None;
    let mut identity = true;
    for header in headers {
        let name = header.name();
        if name.eq_ignore_ascii_case("Content-Type") || name.eq_ignore_ascii_case("c") {
            let kind = header.value().split(';').next().unwrap_or("").trim();
            if sdp
                .replace(kind.eq_ignore_ascii_case("application/sdp"))
                .is_some()
            {
                return Err(Rejection::Malformed);
            }
        } else if name.eq_ignore_ascii_case("Content-Disposition") {
            if usage.replace(disposition(header.value())?).is_some() {
                return Err(Rejection::Malformed);
            }
        } else if name.eq_ignore_ascii_case("Content-Encoding") || name.eq_ignore_ascii_case("e") {
            identity &= header
                .value()
                .split(',')
                .all(|coding| coding.trim().eq_ignore_ascii_case("identity"));
        }
    }
    let sdp = sdp.ok_or(Rejection::Malformed)?;
    let (session, optional) = usage.unwrap_or((sdp, false));
    if sdp && session && identity {
        Ok(())
    } else if optional {
        Err(Rejection::OfferRequired)
    } else {
        Err(Rejection::Unsupported)
    }
}

pub(super) fn is_answer(response: &Response) -> bool {
    validate(response.headers.iter(), &response.body).is_ok()
}

pub(super) fn rejection(request: &Request) -> Option<(u16, &'static str, &'static str)> {
    validate(request.headers.iter(), &request.body)
        .err()
        .map(Rejection::reply)
}
