use crate::{contact::route_entries, ContactError, SipError};
use rsipstack::sip::{Headers, Uri};

/// The proxies that asked to stay on the path of one dialog, nearest proxy first.
#[derive(Clone, Default)]
pub(crate) struct RouteSet(Vec<Proxy>);

#[derive(Clone)]
struct Proxy {
    entry: String,
    uri: Uri,
}

impl RouteSet {
    pub(crate) fn from_request(headers: &Headers) -> Result<Self, ContactError> {
        Self::named(headers, "Record-Route")
    }

    /// A response reaches the caller with the route of the request, which starts at the far end.
    pub(crate) fn from_response(headers: &Headers) -> Result<Self, SipError> {
        let mut routes = Self::named(headers, "Record-Route").map_err(refused)?;
        routes.0.reverse();
        Ok(routes)
    }

    pub(crate) fn from_sent(headers: &Headers) -> Result<Self, SipError> {
        Self::named(headers, "Route").map_err(refused)
    }

    fn named(headers: &Headers, name: &str) -> Result<Self, ContactError> {
        let proxies = route_entries(
            headers
                .iter()
                .filter(|header| header.name().eq_ignore_ascii_case(name))
                .map(|header| header.value()),
        )?;
        Ok(Self(
            proxies
                .into_iter()
                .map(|(entry, uri)| Proxy {
                    entry: entry.to_owned(),
                    uri,
                })
                .collect(),
        ))
    }

    pub(crate) fn nearest(&self) -> Option<&Uri> {
        self.0.first().map(|proxy| &proxy.uri)
    }

    pub(crate) fn recorded(&self) -> String {
        self.lines("Record-Route")
    }

    pub(crate) fn route(&self) -> String {
        self.lines("Route")
    }

    fn lines(&self, name: &str) -> String {
        self.0
            .iter()
            .map(|proxy| format!("{name}: {}\r\n", proxy.entry))
            .collect()
    }
}

fn refused(error: ContactError) -> SipError {
    match error {
        ContactError::Invalid => SipError::InvalidPacket,
        ContactError::Unsupported => SipError::Unsupported,
        ContactError::Capacity => SipError::Capacity,
    }
}
