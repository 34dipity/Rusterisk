use crate::SipError;
use rsipstack::sip::{headers::untyped::ToTypedHeader, HeadersExt, Response};
use std::collections::BTreeMap;

const MAX_DIALOGS: usize = 16;

/// Finds a body that describes the session, which `RFC 3261` section 20.11 assumes for SDP.
fn session_body(response: &Response) -> bool {
    if response.body.is_empty() {
        return false;
    }
    let mut sdp = false;
    let mut session = false;
    for header in response.headers.iter() {
        let name = header.name();
        if name.eq_ignore_ascii_case("Content-Type") || name.eq_ignore_ascii_case("c") {
            let kind = header.value().split(';').next().unwrap_or("").trim();
            if sdp || !kind.eq_ignore_ascii_case("application/sdp") {
                return false;
            }
            sdp = true;
        } else if name.eq_ignore_ascii_case("Content-Disposition") {
            let kind = header.value().split(';').next().unwrap_or("").trim();
            if session || !kind.eq_ignore_ascii_case("session") {
                return false;
            }
            session = true;
        }
    }
    sdp
}

/// Keeps the first session description of each early dialog, which `RFC 3261` section 13.2.1 fixes.
#[derive(Default)]
pub(super) struct AnswerPreviews {
    descriptions: BTreeMap<String, Vec<u8>>,
    overflow: bool,
}

impl AnswerPreviews {
    pub(super) fn remember(&mut self, response: Response) -> Result<(), SipError> {
        if response.status_code.code() == 100 || !session_body(&response) {
            return Ok(());
        }
        let remote = response.to_header()?.typed()?;
        let Some(tag) = remote.tag() else {
            return Ok(());
        };
        if self.descriptions.contains_key(tag.value()) {
            return Ok(());
        }
        if self.descriptions.len() == MAX_DIALOGS {
            self.overflow = true;
        } else {
            self.descriptions
                .insert(tag.value().to_owned(), response.body);
        }
        Ok(())
    }

    pub(super) fn select<'a>(&'a self, response: &'a Response) -> Result<&'a [u8], SipError> {
        if !session_body(response) {
            return Err(SipError::Unsupported);
        }
        let remote = response.to_header()?.typed()?;
        let first = remote
            .tag()
            .and_then(|tag| self.descriptions.get(tag.value()));
        match first {
            Some(first) => Ok(first),
            None if self.overflow => Err(SipError::Capacity),
            None => Ok(&response.body),
        }
    }
}
