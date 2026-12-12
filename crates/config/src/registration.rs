use crate::{Protocol, RegistrarUri, RegistrationAddress};

pub(super) enum RoleIssue {
    ServerTransport,
    ClientTransport,
    RegistrarRequiresSecureClient,
    ContactRequiresSecureRegistrar,
}

impl RoleIssue {
    pub(super) const fn reason(&self) -> &'static str {
        match self {
            Self::ServerTransport | Self::ClientTransport => {
                "registration URI conflicts with its transport"
            }
            Self::RegistrarRequiresSecureClient => {
                "SIPS registrar scheme requires SIPS Contact and client_uri schemes"
            }
            Self::ContactRequiresSecureRegistrar => {
                "SIPS Contact scheme requires the registrar Request-URI scheme to be SIPS"
            }
        }
    }
}

pub(super) fn validate_roles(
    protocol: Protocol,
    server_uri: &RegistrarUri,
    client_uri: &RegistrationAddress,
) -> Result<(), RoleIssue> {
    if server_uri.protocol() != protocol {
        return Err(RoleIssue::ServerTransport);
    }
    if client_uri.is_secure() && protocol != Protocol::Tls {
        return Err(RoleIssue::ClientTransport);
    }
    match (server_uri.is_secure(), client_uri.is_secure()) {
        (true, false) => Err(RoleIssue::RegistrarRequiresSecureClient),
        (false, true) => Err(RoleIssue::ContactRequiresSecureRegistrar),
        (false, false) | (true, true) => Ok(()),
    }
}

pub(super) fn valid_contact_user(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && valid_user(value)
}

pub(super) fn valid_user(value: &str) -> bool {
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            if !bytes.next().is_some_and(|byte| byte.is_ascii_hexdigit())
                || !bytes.next().is_some_and(|byte| byte.is_ascii_hexdigit())
            {
                return false;
            }
        } else if !byte.is_ascii_alphanumeric() && !b"-_.!~*'()&=+$,;?/".contains(&byte) {
            return false;
        }
    }
    true
}
