use crate::SipError;
use rsipstack::sip::{headers::untyped::ToTypedHeader, HeadersExt, Response};
use std::collections::BTreeMap;

const MAX_DIALOGS: usize = 16;

/// Keeps the first session description of each early dialog, which `RFC 3261` section 13.2.1 fixes.
#[derive(Default)]
pub(super) struct AnswerPreviews {
    descriptions: BTreeMap<String, Vec<u8>>,
}

impl AnswerPreviews {
    pub(super) fn remember(&mut self, response: Response) -> Result<(), SipError> {
        if response.body.is_empty() || response.status_code.code() == 100 {
            return Ok(());
        }
        let remote = response.to_header()?.typed()?;
        let Some(tag) = remote.tag() else {
            return Ok(());
        };
        if !self.descriptions.contains_key(tag.value()) && self.descriptions.len() < MAX_DIALOGS {
            self.descriptions
                .insert(tag.value().to_owned(), response.body);
        }
        Ok(())
    }

    pub(super) fn select<'a>(&'a self, response: &'a Response) -> Result<&'a [u8], SipError> {
        let remote = response.to_header()?.typed()?;
        let first = remote
            .tag()
            .and_then(|tag| self.descriptions.get(tag.value()));
        Ok(first.unwrap_or(&response.body))
    }
}
