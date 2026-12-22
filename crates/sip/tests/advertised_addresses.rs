#[path = "../../../xtask/fuzz/src/advertised.rs"]
mod advertised;
pub mod profiles;
use rsipstack::sip::{
    headers::{
        auth::{Algorithm, AuthQop},
        typed::WwwAuthenticate,
        untyped::ToTypedHeader,
    },
    services::DigestGenerator,
    HeadersExt, Method, Request, SipMessage, Uri,
};
use rusterisk_config::{Config, Protocol};
use rusterisk_sip::{
    Engine, Outbound, OutboundProfile, Output, ReachableAddress, ReferProgress,
    RegistrationIdentity, RegistrationTransaction, RegistrationTransactionEvent, RejectReason,
    SipError, SipEvent,
};
use std::{collections::BTreeSet, net::SocketAddr};

struct Line {
    wildcard: &'static str,
    signaling: &'static str,
    media: &'static str,
    phone: &'static str,
    connection: &'static str,
}

const LINES: [Line; 2] = [
    Line {
        wildcard: "0.0.0.0:5060",
        signaling: "192.0.2.15:5060",
        media: "198.51.100.15:10000",
        phone: "192.0.2.20:5061",
        connection: "IN IP4 192.0.2.20",
    },
    Line {
        wildcard: "[::]:5060",
        signaling: "[2001:db8::15]:5060",
        media: "[2001:db8:1::15]:10000",
        phone: "[2001:db8::20]:5061",
        connection: "IN IP6 2001:db8::20",
    },
];

// The scenarios below must produce exactly these messages, so none can drop out of the check unseen.
const KINDS: [&str; 22] = [
    "100 INVITE",
    "180 INVITE",
    "183 INVITE",
    "200 BYE",
    "200 CANCEL",
    "200 INFO",
    "200 INVITE",
    "200 OPTIONS",
    "200 REFER",
    "200 REGISTER",
    "200 SUBSCRIBE",
    "401 INVITE",
    "401 REGISTER",
    "404 INVITE",
    "487 INVITE",
    "ACK",
    "BYE",
    "CANCEL",
    "INFO",
    "INVITE",
    "NOTIFY",
    "REGISTER",
];

fn parsed(packet: &[u8]) -> Result<Request, SipError> {
    match SipMessage::try_from(packet)? {
        SipMessage::Request(request) => Ok(request),
        SipMessage::Response(_) => Err(SipError::InvalidPacket),
    }
}

fn first(output: &Output, start: &str) -> Result<Vec<u8>, SipError> {
    output
        .datagrams
        .iter()
        .find(|packet| packet.bytes.starts_with(start.as_bytes()))
        .map(|packet| packet.bytes.clone())
        .ok_or(SipError::InvalidPacket)
}

fn header(packet: &[u8], name: &str) -> Result<String, SipError> {
    std::str::from_utf8(packet)?
        .split("\r\n")
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
        .map(str::to_owned)
        .ok_or(SipError::InvalidPacket)
}

impl Line {
    fn config(&self) -> Result<Config, SipError> {
        let mut config = profiles::phone("phone", "auth", "101", "phone", "password")?;
        config.aors[0].max_contacts = 1;
        profiles::transport(&mut config, "signaling", Protocol::Udp);
        config.transports[0].bind = self.wildcard.parse()?;
        config.auth[0].realm = "pbx".into();
        config.aors[0].contact = Some(format!("sip:phone@{}", self.phone));
        config.endpoints[0].outbound_auth.push("auth".into());
        config.endpoints[0].allow_transfer = true;
        Ok(config)
    }

    fn body(&self, version: u32, direction: &str) -> String {
        let connection = self.connection;
        format!("v=0\r\no=- 1 {version} {connection}\r\ns=call\r\nc={connection}\r\nt=0 0\r\nm=audio 10002 RTP/AVP 0 101\r\na=rtpmap:101 telephone-event/8000\r\na={direction}\r\n")
    }

    fn reply(
        &self,
        request: &[u8],
        status: &str,
        extra: &str,
        body: &str,
    ) -> Result<Vec<u8>, SipError> {
        let mut to = header(request, "To")?;
        if !to.contains(";tag=") {
            to.push_str(";tag=phone");
        }
        Ok(format!(
            "SIP/2.0 {status}\r\nVia: {}\r\nFrom: {}\r\nTo: {to}\r\nCall-ID: {}\r\nCSeq: {}\r\nContact: <sip:phone@{}>\r\n{extra}Content-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{body}",
            header(request, "Via")?,
            header(request, "From")?,
            header(request, "Call-ID")?,
            header(request, "CSeq")?,
            self.phone,
            body.len()
        )
        .into_bytes())
    }
}

// The phone's side of one dialog.
struct Dialog {
    target: String,
    from: String,
    to: String,
    call: String,
}

struct Wire<'a> {
    line: &'a Line,
    engine: Engine,
    kinds: &'a mut BTreeSet<String>,
    now: u64,
}

impl Wire<'_> {
    fn new<'a>(line: &'a Line, kinds: &'a mut BTreeSet<String>) -> Result<Wire<'a>, SipError> {
        Ok(Wire {
            line,
            engine: Engine::new(line.config()?, [7; 32]),
            kinds,
            now: 0,
        })
    }

    fn check(&mut self, packet: &[u8]) -> Result<(), SipError> {
        let text = std::str::from_utf8(packet)?;
        let signaling: SocketAddr = self.line.signaling.parse()?;
        let media: SocketAddr = self.line.media.parse()?;
        let addresses = advertised::read(text).ok_or(SipError::InvalidPacket)?;
        for address in addresses {
            let expected = match address.field {
                "o=" | "c=" => media,
                _ => signaling,
            };
            assert_eq!(address.ip, expected.ip(), "{} in {text}", address.field);
            if let Some(port) = address.port {
                assert_eq!(port, expected.port(), "{} in {text}", address.field);
            }
        }
        let start = text.split("\r\n").next().unwrap_or_default();
        let kind = match start.strip_prefix("SIP/2.0 ") {
            Some(status) => {
                let sequence = header(packet, "CSeq")?;
                let method = sequence.split(' ').nth(1).unwrap_or_default();
                format!("{} {method}", status.split(' ').next().unwrap_or_default())
            }
            None => start.split(' ').next().unwrap_or_default().to_owned(),
        };
        self.kinds.insert(kind);
        Ok(())
    }

    fn run(
        &mut self,
        step: impl FnOnce(&mut Engine, u64) -> Result<Output, SipError>,
    ) -> Result<Output, SipError> {
        self.now += 1;
        let output = step(&mut self.engine, self.now)?;
        for packet in &output.datagrams {
            self.check(&packet.bytes)?;
        }
        Ok(output)
    }

    fn receive(&mut self, packet: &[u8]) -> Result<Output, SipError> {
        let phone = self.line.phone.parse()?;
        let local = ReachableAddress::new(self.line.signaling.parse()?)?;
        self.run(|engine, now| engine.receive_at(packet, phone, None, Some(local), now))
    }

    fn request(
        &mut self,
        dialog: &Dialog,
        method: &str,
        sequence: u32,
        extra: &str,
        body: &str,
    ) -> Result<Output, SipError> {
        let phone = self.line.phone;
        let content = match method {
            "INFO" => "application/dtmf-relay",
            _ => "application/sdp",
        };
        let packet = format!("{method} {} SIP/2.0\r\nVia: SIP/2.0/UDP {phone};branch=z9hG4bK-{method}-{sequence}-{};rport\r\nFrom: {}\r\nTo: {}\r\nCall-ID: {}\r\nCSeq: {sequence} {method}\r\nContact: <sip:phone@{phone}>\r\nMax-Forwards: 70\r\n{extra}Content-Type: {content}\r\nContent-Length: {}\r\n\r\n{body}", dialog.target, dialog.call, dialog.from, dialog.to, dialog.call, body.len());
        self.receive(packet.as_bytes())
    }

    fn originate(&mut self) -> Result<Vec<u8>, SipError> {
        let line = self.line;
        let config = line.config()?;
        let output = self.run(|engine, now| {
            let prepared = engine
                .prepare_outbound(OutboundProfile::capture(&config, "phone")?, now)?
                .advertise(ReachableAddress::new(line.signaling.parse()?)?);
            let outbound = Outbound {
                id: "outgoing".into(),
                generation: now,
                endpoint: "phone".into(),
                caller: "100".into(),
                local_rtp: line.media.parse()?,
            };
            engine.originate_prepared(outbound, prepared, None, None, now)
        })?;
        first(&output, "INVITE ")
    }

    // Answers a request that the server sent, such as NOTIFY or BYE.
    fn accept(&mut self, output: &Output, method: &str) -> Result<(), SipError> {
        let reply = self.line.reply(&first(output, method)?, "200 OK", "", "")?;
        self.receive(&reply)?;
        Ok(())
    }

    // Uses each message that an established call can carry, then ends the call from the server.
    fn converse(&mut self, dialog: &Dialog, id: &str, generation: u64) -> Result<(), SipError> {
        let held = self.line.body(2, "sendonly");
        self.request(dialog, "INVITE", 11, "", &held)?;
        self.request(dialog, "ACK", 11, "", "")?;
        self.request(dialog, "INFO", 12, "", "Signal=5\r\nDuration=120\r\n")?;
        let digit = rusterisk_core::DtmfDigit::Hash;
        let sent = self.run(|engine, now| engine.send_info(id, generation, digit, 120, now))?;
        self.accept(&sent, "INFO ")?;
        let referred = self.request(
            dialog,
            "REFER",
            13,
            "Refer-To: <sip:200@target.invalid>\r\n",
            "",
        )?;
        let Some(SipEvent::BlindTransferRequested { refer, .. }) = referred.events.first() else {
            return Err(SipError::InvalidPacket);
        };
        let key = refer.key();
        let accepted =
            self.run(|engine, now| engine.refer_progress(key, ReferProgress::Trying, now))?;
        self.accept(&accepted, "NOTIFY ")?;
        let refreshed = self.request(
            dialog,
            "SUBSCRIBE",
            14,
            "Event: refer;id=13\r\nExpires: 120\r\n",
            "",
        )?;
        self.accept(&refreshed, "NOTIFY ")?;
        let ended = self.run(|engine, now| engine.cancel(id, generation, now))?;
        self.accept(&ended, "BYE ")
    }

    fn outgoing_calls(&mut self) -> Result<(), SipError> {
        let line = self.line;
        let invite = self.originate()?;
        self.receive(&line.reply(&invite, "180 Ringing", "", "")?)?;
        let generation = self.now - 1;
        let cancelled = self.run(|engine, now| engine.cancel("outgoing", generation, now))?;
        self.accept(&cancelled, "CANCEL ")?;

        let invite = self.originate()?;
        let generation = self.now;
        let challenge = "WWW-Authenticate: Digest realm=\"pbx\", nonce=\"phone\", algorithm=MD5, qop=\"auth\"\r\n";
        let retried = self.receive(&line.reply(&invite, "401 Unauthorized", challenge, "")?)?;
        let invite = first(&retried, "INVITE ")?;
        let answer = line.reply(&invite, "200 OK", "", &line.body(1, "sendrecv"))?;
        self.receive(&answer)?;
        let dialog = Dialog {
            target: parsed(&invite)?.contact_header()?.typed()?.uri.to_string(),
            from: header(&answer, "To")?,
            to: header(&invite, "From")?,
            call: header(&invite, "Call-ID")?,
        };
        self.converse(&dialog, "outgoing", generation)
    }

    // Sends a request, answers its challenge, and returns the reply to the second attempt.
    fn authenticated(
        &mut self,
        dialog: &Dialog,
        method: Method,
        extra: &str,
        body: &str,
    ) -> Result<Output, SipError> {
        let name = method.to_string();
        let refused = self.request(dialog, &name, 1, extra, body)?;
        let challenge = WwwAuthenticate::parse(&header(
            &first(&refused, "SIP/2.0 401")?,
            "WWW-Authenticate",
        )?)?;
        let digest = DigestGenerator {
            username: "phone",
            password: "password",
            nonce: &challenge.nonce,
            uri: &Uri::try_from(dialog.target.as_str())?,
            realm: &challenge.realm,
            method: &method,
            qop: Some(&AuthQop::Auth {
                cnonce: "phone".into(),
                nc: 1,
            }),
            algorithm: Algorithm::Md5,
        }
        .compute();
        let authorization = format!("Authorization: Digest username=\"phone\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{digest}\", algorithm=MD5, qop=auth, cnonce=\"phone\", nc=00000001\r\n", challenge.realm, challenge.nonce, dialog.target);
        self.request(dialog, &name, 2, &format!("{extra}{authorization}"), body)
    }

    // Starts a call from the phone and returns its identifier.
    fn incoming(&mut self, dialog: &Dialog) -> Result<String, SipError> {
        let body = self.line.body(1, "sendrecv");
        let admitted = self.authenticated(dialog, Method::Invite, "", &body)?;
        match admitted.events.first() {
            Some(SipEvent::Incoming { id, .. }) => Ok(id.clone()),
            Some(_) | None => Err(SipError::InvalidPacket),
        }
    }

    fn dialog(&self, call: &str) -> Dialog {
        let target = format!("sip:101@{}", self.line.signaling);
        Dialog {
            from: "<sip:phone@phone.invalid>;tag=phone".into(),
            to: format!("<{target}>"),
            call: call.into(),
            target,
        }
    }

    fn incoming_calls(&mut self) -> Result<(), SipError> {
        let media = self.line.media;
        let rejected = self.dialog("rejected");
        let id = self.incoming(&rejected)?;
        self.run(|engine, now| engine.reject(&id, RejectReason::NoRoute, now))?;

        let abandoned = self.dialog("abandoned");
        self.incoming(&abandoned)?;
        self.cancel(&abandoned)?;

        let mut dialog = self.dialog("answered");
        let id = self.incoming(&dialog)?;
        self.run(|engine, now| engine.ring_at(&id, now))?;
        self.run(|engine, now| engine.progress(&id, 7, media.parse()?, now))?;
        let answered = self.run(|engine, now| engine.answer(&id, 7, media.parse()?, now))?;
        dialog.to = header(&first(&answered, "SIP/2.0 200")?, "To")?;
        self.request(&dialog, "ACK", 2, "", "")?;
        self.converse(&dialog, &id, 7)?;

        let mut dialog = self.dialog("hung-up");
        let id = self.incoming(&dialog)?;
        let answered = self.run(|engine, now| engine.answer(&id, 8, media.parse()?, now))?;
        dialog.to = header(&first(&answered, "SIP/2.0 200")?, "To")?;
        self.request(&dialog, "ACK", 2, "", "")?;
        self.request(&dialog, "BYE", 3, "", "")?;
        Ok(())
    }

    // CANCEL shares the branch of the INVITE that it ends.
    fn cancel(&mut self, dialog: &Dialog) -> Result<(), SipError> {
        let phone = self.line.phone;
        let packet = format!("CANCEL {} SIP/2.0\r\nVia: SIP/2.0/UDP {phone};branch=z9hG4bK-INVITE-2-{};rport\r\nFrom: {}\r\nTo: {}\r\nCall-ID: {}\r\nCSeq: 2 CANCEL\r\nMax-Forwards: 70\r\nContent-Length: 0\r\n\r\n", dialog.target, dialog.call, dialog.from, dialog.to, dialog.call);
        self.receive(packet.as_bytes())?;
        Ok(())
    }

    fn registrations(&mut self) -> Result<(), SipError> {
        let dialog = self.dialog("registrar");
        self.request(&dialog, "OPTIONS", 1, "", "")?;
        self.authenticated(&dialog, Method::Register, "Expires: 60\r\n", "")?;
        let server = format!("sip:{}", self.line.phone);
        let settings = profiles::registration(Protocol::Udp, &server, "sip:line@provider.example")?;
        let mut registration = RegistrationTransaction::new(
            &settings,
            self.line.signaling.parse()?,
            self.line.phone.parse()?,
            RegistrationIdentity::new(1, 1, 1)?,
            0,
        )?;
        match registration.poll(0)? {
            Some(RegistrationTransactionEvent::Transmit(packet)) => self.check(&packet.bytes),
            Some(_) | None => Err(SipError::InvalidPacket),
        }
    }
}

#[test]
fn every_outgoing_message_names_only_the_addresses_that_route_to_the_phone() -> Result<(), SipError>
{
    for line in &LINES {
        let mut kinds = BTreeSet::new();
        let mut wire = Wire::new(line, &mut kinds)?;
        wire.outgoing_calls()?;
        wire.incoming_calls()?;
        wire.registrations()?;
        assert_eq!(kinds.iter().collect::<Vec<_>>(), KINDS, "{}", line.wildcard);
    }
    Ok(())
}

#[test]
fn no_operation_writes_an_audio_address_that_cannot_receive() -> Result<(), SipError> {
    for media in ["0.0.0.0:10000", "224.0.0.1:10000", "192.0.2.15:0"] {
        let line = Line { media, ..LINES[0] };
        let mut kinds = BTreeSet::new();
        assert!(
            Wire::new(&line, &mut kinds)?.originate().is_err(),
            "{media}"
        );
        let mut wire = Wire::new(&line, &mut kinds)?;
        let dialog = wire.dialog("refused");
        let id = wire.incoming(&dialog)?;
        assert!(
            wire.run(|engine, now| engine.answer(&id, 7, media.parse()?, now))
                .is_err(),
            "{media}"
        );
    }
    Ok(())
}
