use crate::SipError;
use rsipstack::sip::{headers::untyped::ToTypedHeader, HeadersExt, Response};
use std::collections::BTreeMap;

const MAX_DIALOGS: usize = 16;

/// Keeps the first session description of each early dialog, which `RFC 3261` section 13.2.1 fixes.
#[derive(Default)]
pub(super) struct AnswerPreviews {
    descriptions: BTreeMap<String, Vec<u8>>,
    overflow: bool,
}

impl AnswerPreviews {
    pub(super) fn remember(&mut self, response: Response) -> Result<(), SipError> {
        if response.status_code.code() == 100 || !crate::session_body::is_answer(&response) {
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
        if !crate::session_body::is_answer(response) {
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
