use rusterisk_config::{
    Auth, Protocol, RegistrarUri, Registration as Settings, RegistrationAddress,
};
use rusterisk_sip::{
    Datagram, ReachableAddress, RegistrationAuthentication, RegistrationIdentity,
    RegistrationResponse, RegistrationTransaction, RegistrationTransactionEvent, SipError, Wake,
};
use std::net::SocketAddr;

/// The registration that one phone renews with the server.
pub struct Registration {
    settings: Settings,
    credentials: Vec<Auth>,
    transaction: Option<RegistrationTransaction>,
    sequence: u32,
    pub accepted: usize,
}

impl Registration {
    pub fn new(user: &str, server: SocketAddr, credentials: Vec<Auth>) -> Result<Self, SipError> {
        let invalid = |_| SipError::Unsupported;
        Ok(Self {
            settings: Settings {
                name: "server".into(),
                transport: "udp".into(),
                outbound_auth: "server".into(),
                server_uri: RegistrarUri::parse(Protocol::Udp, &format!("sip:{server}"))
                    .map_err(invalid)?,
                client_uri: RegistrationAddress::parse(&format!("sip:{user}@{}", server.ip()))
                    .map_err(invalid)?,
                expiration: 3600,
                contact_user: user.into(),
                retry_interval: 60,
                forbidden_retry_interval: 0,
                fatal_retry_interval: 0,
                max_retries: 10,
                max_random_initial_delay: 10,
                auth_rejection_permanent: true,
            },
            credentials,
            transaction: None,
            sequence: 0,
            accepted: 0,
        })
    }

    pub fn start(
        &mut self,
        local: ReachableAddress,
        server: SocketAddr,
        now: u64,
    ) -> Result<Option<Datagram>, SipError> {
        if self.transaction.is_some() {
            return Ok(None);
        }
        let identity = self.identity()?;
        self.transaction = Some(RegistrationTransaction::new(
            &self.settings,
            local,
            server,
            identity,
            now,
        )?);
        self.tick(now)
    }

    fn identity(&mut self) -> Result<RegistrationIdentity, SipError> {
        self.sequence += 1;
        RegistrationIdentity::new(1, self.sequence, self.sequence.into())
    }

    pub fn wake(&self) -> Wake {
        self.transaction
            .as_ref()
            .and_then(RegistrationTransaction::next_deadline)
            .map_or(Wake::Idle, Wake::At)
    }

    pub fn tick(&mut self, now: u64) -> Result<Option<Datagram>, SipError> {
        let Some(transaction) = &mut self.transaction else {
            return Ok(None);
        };
        let event = transaction.poll(now)?;
        self.observe(event, now)
    }

    pub fn receive(
        &mut self,
        message: &[u8],
        peer: SocketAddr,
        now: u64,
    ) -> Result<Option<Datagram>, SipError> {
        let Some(transaction) = &mut self.transaction else {
            return Ok(None);
        };
        let event = transaction.receive(message, peer, now)?;
        self.observe(event, now)
    }

    fn observe(
        &mut self,
        event: Option<RegistrationTransactionEvent>,
        now: u64,
    ) -> Result<Option<Datagram>, SipError> {
        match event {
            Some(RegistrationTransactionEvent::Transmit(packet)) => Ok(Some(packet)),
            Some(RegistrationTransactionEvent::Response(response)) => self.answer(response, now),
            Some(RegistrationTransactionEvent::TimedOut) => {
                self.transaction = None;
                Ok(None)
            }
            Some(RegistrationTransactionEvent::Provisional(_)) | None => Ok(None),
        }
    }

    fn answer(
        &mut self,
        response: RegistrationResponse,
        now: u64,
    ) -> Result<Option<Datagram>, SipError> {
        self.transaction = None;
        if (200..300).contains(&response.status()) {
            self.accepted += 1;
            return Ok(None);
        }
        let identity = self.identity()?;
        let nonce = format!("{:016x}", self.sequence);
        match response.authenticate(&self.credentials, identity, &nonce, 1, now)? {
            RegistrationAuthentication::Retry(transaction) => {
                self.transaction = Some(transaction);
                self.tick(now)
            }
            RegistrationAuthentication::Rejected(_) => Ok(None),
        }
    }
}

/// Whether the message answers a registration.
pub fn answers(message: &[u8]) -> bool {
    std::str::from_utf8(message).is_ok_and(|message| {
        message.starts_with("SIP/2.0 ")
            && message
                .lines()
                .any(|line| line.starts_with("CSeq: ") && line.ends_with(" REGISTER"))
    })
}
