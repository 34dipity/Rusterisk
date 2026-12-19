use crate::{
    calls::{advertises_only, Defect},
    registration::{answers, Registration},
    OracleError,
};
use rusterisk_config::Config;
use rusterisk_sip::{
    Datagram, Engine, Outbound, OutboundProfile, Output, ReachableAddress, RejectReason, Retained,
    SipError, SipEvent, Wake, MAX_MESSAGE,
};
use std::{
    collections::VecDeque,
    net::{IpAddr, Ipv4Addr, SocketAddr},
};

const SERVER: &str = "sip = '0.0.0.0:5060'\n[extensions.101]\npassword = 'phone-password'\n[trunks.line]\nusername = 'line'\npassword = 'line-password'\ncontact = 'sip:line@198.51.100.20:5062'\n";
const PHONE: &str = "sip = '192.0.2.20:5061'\n[extensions.900]\npassword = 'unused'\n[trunks.server]\nusername = '101'\npassword = 'phone-password'\ncontact = 'sip:102@192.0.2.15:5060'\n";
const GATEWAY: &str = "sip = '198.51.100.20:5062'\n[extensions.900]\npassword = 'unused'\n[trunks.server]\nusername = 'line'\npassword = 'line-password'\ncontact = 'sip:5550101@198.51.100.15:5060'\n";

/// The most packets or timer turns that one wait may take.
const TURNS: usize = 4096;

/// The most calls that one host places or keeps at a time.
const MAX_CALLS: usize = 4;

/// One phone and the two server addresses that reach it.
struct Line {
    endpoint: &'static str,
    phone: SocketAddr,
    phone_audio: SocketAddr,
    server: SocketAddr,
    server_audio: SocketAddr,
}

const fn address(ip: [u8; 4], port: u16) -> SocketAddr {
    let [a, b, c, d] = ip;
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(a, b, c, d)), port)
}

const LINES: [Line; 2] = [
    Line {
        endpoint: "101",
        phone: address([192, 0, 2, 20], 5061),
        phone_audio: address([192, 0, 2, 21], 10000),
        server: address([192, 0, 2, 15], 5060),
        server_audio: address([203, 0, 113, 1], 10000),
    },
    Line {
        endpoint: "line",
        phone: address([198, 51, 100, 20], 5062),
        phone_audio: address([198, 51, 100, 21], 10002),
        server: address([198, 51, 100, 15], 5060),
        server_audio: address([203, 0, 113, 2], 10002),
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Party {
    Server,
    Phone(usize),
}

impl Party {
    pub const ALL: [Self; 3] = [Self::Server, Self::Phone(0), Self::Phone(1)];

    pub const fn other(self, line: usize) -> Self {
        match self {
            Self::Server => Self::Phone(line),
            Self::Phone(_) => Self::Server,
        }
    }

    const fn signaling(self, line: usize) -> SocketAddr {
        match self {
            Self::Server => LINES[line].server,
            Self::Phone(_) => LINES[line].phone,
        }
    }

    const fn audio(self, line: usize) -> SocketAddr {
        match self {
            Self::Server => LINES[line].server_audio,
            Self::Phone(_) => LINES[line].phone_audio,
        }
    }

    const fn endpoint(self, line: usize) -> &'static str {
        match self {
            Self::Server => LINES[line].endpoint,
            Self::Phone(_) => "server",
        }
    }

    fn line(self, matches: impl Fn(&Line) -> bool) -> Option<usize> {
        match self {
            Self::Server => LINES.iter().position(matches),
            Self::Phone(line) => Some(line),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Placed,
    Offered,
    Answered,
    /// This side ended the call, and its engine can still report the end once.
    Left,
}

struct Call {
    id: String,
    /// The Call-ID that both sides share.
    dialog: String,
    generation: u64,
    line: usize,
    stage: Stage,
}

struct Host {
    config: Config,
    engine: Engine,
    calls: Vec<Call>,
}

impl Host {
    fn new(settings: &str, seed: u8) -> Result<Self, OracleError> {
        let mut config = Config::from_toml(settings).map_err(|_| OracleError::CallSetup)?;
        // Every phone here runs an engine, which challenges the caller of an extension too.
        for endpoint in &mut config.endpoints {
            if endpoint.outbound_auth.is_empty() {
                endpoint.outbound_auth.push(endpoint.auth.clone());
            }
        }
        Ok(Self {
            engine: Engine::new(config.clone(), [seed; 32]),
            config,
            calls: Vec::new(),
        })
    }

    fn active(&self) -> impl Iterator<Item = &Call> {
        self.calls.iter().filter(|call| call.stage != Stage::Left)
    }

    fn answered(&self, dialog: &str) -> bool {
        self.active()
            .any(|call| call.stage == Stage::Answered && call.dialog == dialog)
    }

    fn call(&mut self, id: &str) -> Result<&mut Call, OracleError> {
        self.calls
            .iter_mut()
            .find(|call| call.id == id)
            .ok_or(OracleError::CallUnknown)
    }

    fn forget(&mut self, id: &str) -> Result<(), OracleError> {
        let index = self
            .calls
            .iter()
            .position(|call| call.id == id)
            .ok_or(OracleError::CallUnknown)?;
        self.calls.remove(index);
        Ok(())
    }
}

#[derive(Clone)]
struct Packet {
    from: SocketAddr,
    to: SocketAddr,
    bytes: Vec<u8>,
}

/// A server on a wildcard listener, two phones, and the packets between them.
/// Each packet travels to the address that its sender chose, as a real network carries it.
pub struct Network {
    server: Host,
    phones: [Host; 2],
    /// The first phone registers, and the gateway has a fixed address.
    registration: Registration,
    packets: VecDeque<Packet>,
    now: u64,
    placed: u64,
    defect: Option<Defect>,
    pub lost: usize,
    pub repeated: usize,
    pub damaged: usize,
    pub rang: usize,
    /// Whether a damaged packet can still explain what a host does.
    suspect: bool,
}

fn setup<T>(result: Result<T, SipError>) -> Result<T, OracleError> {
    result.map_err(|_| OracleError::CallSetup)
}

/// A phone sends a request to the address in its first line, which comes from the server's Contact.
fn request_target(message: &[u8]) -> Result<Option<SocketAddr>, OracleError> {
    let line = std::str::from_utf8(message)
        .ok()
        .and_then(|message| message.lines().next())
        .ok_or(OracleError::CallDestination)?;
    if line.starts_with("SIP/2.0 ") {
        return Ok(None);
    }
    line.split(' ')
        .nth(1)
        .and_then(|uri| uri.strip_prefix("sip:"))
        .and_then(|uri| uri.rsplit('@').next()?.split(';').next()?.parse().ok())
        .map(Some)
        .ok_or(OracleError::CallDestination)
}

fn dialog(message: &[u8]) -> Result<String, OracleError> {
    std::str::from_utf8(message)
        .ok()
        .and_then(|message| {
            message
                .lines()
                .find_map(|line| line.strip_prefix("Call-ID: "))
        })
        .map(Into::into)
        .ok_or(OracleError::CallUnknown)
}

/// Replaces the planted text wherever a message carries it.
fn plant(
    message: &mut Vec<u8>,
    defect: Option<(&'static str, &'static str)>,
) -> Result<(), OracleError> {
    if let Some((from, to)) = defect {
        let text = std::str::from_utf8(message).map_err(|_| OracleError::CallSetup)?;
        *message = text.replace(from, to).into_bytes();
    }
    Ok(())
}

impl Network {
    pub fn new(defect: Option<Defect>) -> Result<Self, OracleError> {
        let phone = Host::new(PHONE, 2)?;
        let mut credentials = phone.config.auth.clone();
        credentials.retain(|credential| credential.username == LINES[0].endpoint);
        Ok(Self {
            server: Host::new(SERVER, 1)?,
            phones: [phone, Host::new(GATEWAY, 3)?],
            registration: setup(Registration::new(
                LINES[0].endpoint,
                LINES[0].server,
                credentials,
            ))?,
            packets: VecDeque::new(),
            now: 0,
            placed: 0,
            defect,
            lost: 0,
            repeated: 0,
            damaged: 0,
            rang: 0,
            suspect: false,
        })
    }

    const fn host(&self, party: Party) -> &Host {
        match party {
            Party::Server => &self.server,
            Party::Phone(line) => &self.phones[line],
        }
    }

    const fn host_mut(&mut self, party: Party) -> &mut Host {
        match party {
            Party::Server => &mut self.server,
            Party::Phone(line) => &mut self.phones[line],
        }
    }

    /// Sends what a host wrote on its own or in reply to a received packet.
    fn send(
        &mut self,
        party: Party,
        output: Output,
        received: Option<&[u8]>,
    ) -> Result<(), OracleError> {
        for datagram in output.datagrams {
            self.transmit(party, datagram)?;
        }
        for event in output.events {
            self.observe(party, event, received)?;
        }
        Ok(())
    }

    /// Checks one message of a host and gives it to the network.
    fn transmit(&mut self, party: Party, mut datagram: Datagram) -> Result<(), OracleError> {
        let (written, carried) = match (party, self.defect) {
            (Party::Server, Some(Defect::Written(from, to))) => (Some((from, to)), None),
            (Party::Server, Some(Defect::Carried(from, to))) => (None, Some((from, to))),
            (Party::Server, None) | (Party::Phone(_), _) => (None, None),
        };
        plant(&mut datagram.bytes, written)?;
        if datagram.bytes.len() > MAX_MESSAGE {
            return Err(OracleError::SignalingCapacity);
        }
        let Some(line) = party.line(|line| line.phone == datagram.peer) else {
            return if self.suspect {
                Ok(())
            } else {
                Err(OracleError::CallDestination)
            };
        };
        let from = party.signaling(line);
        advertises_only(&datagram.bytes, from, party.audio(line))?;
        plant(&mut datagram.bytes, carried)?;
        let to = match party {
            Party::Server => None,
            Party::Phone(_) => match request_target(&datagram.bytes) {
                Err(_) if self.suspect => return Ok(()),
                target => target?,
            },
        };
        self.packets.push_back(Packet {
            from,
            to: to.unwrap_or(datagram.peer),
            bytes: datagram.bytes,
        });
        Ok(())
    }

    fn observe(
        &mut self,
        party: Party,
        event: SipEvent,
        received: Option<&[u8]>,
    ) -> Result<(), OracleError> {
        let suspect = self.suspect;
        let host = self.host_mut(party);
        match event {
            SipEvent::Incoming {
                id,
                endpoint,
                session,
                ..
            } => {
                let line = party
                    .line(|line| line.endpoint == endpoint)
                    .ok_or(OracleError::CallUnknown)?;
                if !suspect && session.remote != party.other(line).audio(line) {
                    return Err(OracleError::CallAudio);
                }
                host.calls.push(Call {
                    id,
                    dialog: dialog(received.ok_or(OracleError::CallUnknown)?)?,
                    generation: 0,
                    line,
                    stage: Stage::Offered,
                });
            }
            SipEvent::Answered { id, session, .. } => {
                let call = host.call(&id)?;
                if !suspect && session.remote != party.other(call.line).audio(call.line) {
                    return Err(OracleError::CallAudio);
                }
                if call.stage != Stage::Left {
                    call.stage = Stage::Answered;
                }
            }
            SipEvent::Ended { id, .. } | SipEvent::IncomingEnded { id, .. } => host.forget(&id)?,
            SipEvent::Ringing { .. } => self.rang += 1,
            SipEvent::PeerDirection { .. }
            | SipEvent::DtmfReceived { .. }
            | SipEvent::EndpointContact { .. }
            | SipEvent::BlindTransferRequested { .. }
            | SipEvent::AttendedTransferRequested { .. }
            | SipEvent::ReferSubscriptionEnded { .. }
            | SipEvent::ForkTeardownFailed { .. } => {}
        }
        Ok(())
    }

    fn deliver(&mut self, packet: Packet) -> Result<(), OracleError> {
        let now = self.now;
        if packet.to == LINES[0].phone && answers(&packet.bytes) {
            let retry = self.registration.receive(&packet.bytes, packet.from, now);
            return match retry {
                Err(_) if self.suspect => Ok(()),
                Err(_) => Err(OracleError::CallRefused),
                Ok(Some(request)) => self.transmit(Party::Phone(0), request),
                Ok(None) => Ok(()),
            };
        }
        let (party, output) =
            if let Some(line) = LINES.iter().position(|line| line.phone == packet.to) {
                let engine = &mut self.phones[line].engine;
                let output = engine.receive(&packet.bytes, packet.from, now);
                (Party::Phone(line), output)
            } else if LINES.iter().any(|line| line.server == packet.to) {
                let local = setup(ReachableAddress::new(packet.to))?;
                let engine = &mut self.server.engine;
                let output = engine.receive_at(&packet.bytes, packet.from, None, Some(local), now);
                (Party::Server, output)
            } else {
                return Ok(());
            };
        let output = match output {
            Err(_) if self.suspect => return Ok(()),
            output => output.map_err(|_| OracleError::CallRefused)?,
        };
        self.send(party, output, Some(&packet.bytes))
    }

    /// Takes one packet out of the network, so a later packet can overtake an earlier one.
    fn take(&mut self, position: usize) -> Option<Packet> {
        let position = position.checked_rem(self.packets.len())?;
        self.packets.remove(position)
    }

    pub fn deliver_one(&mut self, position: usize) -> Result<(), OracleError> {
        self.take(position)
            .map_or(Ok(()), |packet| self.deliver(packet))
    }

    pub fn lose(&mut self, position: usize) {
        self.lost += usize::from(self.take(position).is_some());
    }

    /// Delivers one packet and keeps a copy of it on the way.
    pub fn repeat(&mut self, position: usize) -> Result<(), OracleError> {
        let Some(packet) = self.take(position) else {
            return Ok(());
        };
        self.repeated += 1;
        self.packets.push_back(packet.clone());
        self.deliver(packet)
    }

    /// Changes one byte of the next packet in the given sixteenth of its length.
    pub fn damage(&mut self, sixteenth: usize) {
        let offset = self.damaged;
        let Some(packet) = self.packets.front_mut() else {
            return;
        };
        let part = packet.bytes.len() / 16;
        let Some(byte) = offset
            .checked_rem(part)
            .and_then(|offset| packet.bytes.get_mut(sixteenth * part + offset))
        else {
            return;
        };
        *byte ^= 1;
        self.damaged += 1;
        self.suspect = true;
    }

    /// Delivers every packet, including the replies that arrive meanwhile.
    pub fn deliver_all(&mut self) -> Result<(), OracleError> {
        for _ in 0..TURNS {
            let Some(packet) = self.packets.pop_front() else {
                return Ok(());
            };
            self.deliver(packet)?;
        }
        Err(OracleError::Progress)
    }

    fn wake(&self) -> Option<u64> {
        let wake = Party::ALL
            .into_iter()
            .fold(self.registration.wake(), |wake, party| {
                wake.earliest(self.host(party).engine.wake())
            });
        match wake {
            Wake::Now => Some(self.now),
            Wake::At(at) => Some(at.max(self.now)),
            Wake::Idle => None,
        }
    }

    fn advance(&mut self, now: u64) -> Result<(), OracleError> {
        self.now = now;
        for party in Party::ALL {
            let output = self.host_mut(party).engine.tick(now);
            self.send(party, output.map_err(|_| OracleError::CallClock)?, None)?;
        }
        let renewal = self.registration.tick(now);
        match renewal.map_err(|_| OracleError::CallClock)? {
            Some(request) => self.transmit(Party::Phone(0), request),
            None => Ok(()),
        }
    }

    fn pass(
        &mut self,
        duration: u64,
        after_each_turn: impl Fn(&mut Self) -> Result<(), OracleError>,
    ) -> Result<(), OracleError> {
        let until = self.now + duration;
        for _ in 0..TURNS {
            let next = self.wake().map_or(until, |wake| wake.min(until));
            self.advance(next)?;
            after_each_turn(self)?;
            if next == until {
                return Ok(());
            }
        }
        Err(OracleError::Progress)
    }

    /// Lets time pass while every packet stays in the network.
    pub fn wait(&mut self, duration: u64) -> Result<(), OracleError> {
        self.pass(duration, |_| Ok(()))
    }

    /// Lets time pass until the next deadline of any host while every packet stays in the network.
    pub fn wait_for_deadline(&mut self) -> Result<(), OracleError> {
        self.wake().map_or(Ok(()), |wake| self.advance(wake))
    }

    /// Lets time pass on a network that delivers every packet.
    pub fn hold(&mut self, duration: u64) -> Result<(), OracleError> {
        self.deliver_all()?;
        self.pass(duration, Self::deliver_all)
    }

    fn released(&self) -> Result<(), OracleError> {
        let held = |party| self.host(party).engine.retained() != Retained::default();
        if Party::ALL.into_iter().any(held) {
            return Err(OracleError::CallRetained);
        }
        Ok(())
    }

    /// Lets time pass until no host waits for a deadline, and expects every host to hold nothing.
    pub fn rest(&mut self) -> Result<(), OracleError> {
        self.deliver_all()?;
        for _ in 0..TURNS {
            let Some(wake) = self.wake() else {
                return self.released();
            };
            self.advance(wake)?;
            self.deliver_all()?;
        }
        Err(OracleError::Progress)
    }

    /// Ends every call on a repaired network and expects every host to hold nothing.
    pub fn settle(&mut self) -> Result<(), OracleError> {
        self.deliver_all()?;
        for party in Party::ALL {
            while !self.idle(party) {
                self.leave(party)?;
            }
        }
        self.rest()?;
        self.suspect = false;
        Ok(())
    }

    /// Starts a registration of the first phone, unless one still runs.
    pub fn register(&mut self) -> Result<(), OracleError> {
        let local = setup(ReachableAddress::new(LINES[0].phone))?;
        let request = self.registration.start(local, LINES[0].server, self.now);
        match setup(request)? {
            Some(request) => self.transmit(Party::Phone(0), request),
            None => Ok(()),
        }
    }

    /// The number of registrations that the server accepted.
    pub const fn registrations(&self) -> usize {
        self.registration.accepted
    }

    fn registered(&self) -> bool {
        let peer = self
            .server
            .engine
            .registered_peer(LINES[0].endpoint, self.now);
        peer.is_some()
    }

    pub fn place(&mut self, caller: Party, line: usize) -> Result<(), OracleError> {
        if self.host(caller).active().count() >= MAX_CALLS
            || (caller, line) == (Party::Server, 0) && !self.registered()
        {
            return Ok(());
        }
        self.placed += 1;
        let (now, generation) = (self.now, self.placed);
        let endpoint = caller.endpoint(line);
        let host = self.host_mut(caller);
        let profile = setup(OutboundProfile::capture(&host.config, endpoint))?;
        let prepared = setup(host.engine.prepare_outbound(profile, now))?
            .advertise(setup(ReachableAddress::new(caller.signaling(line)))?);
        let id = format!("call-{generation}");
        let outbound = Outbound {
            id: id.clone(),
            generation,
            endpoint: endpoint.into(),
            caller: "100".into(),
            local_rtp: setup(ReachableAddress::new(caller.audio(line)))?,
        };
        let output = setup(
            host.engine
                .originate_prepared(outbound, prepared, None, None, now),
        )?;
        let invitation = output.datagrams.first().ok_or(OracleError::CallSetup)?;
        host.calls.push(Call {
            id,
            dialog: dialog(&invitation.bytes)?,
            generation,
            line,
            stage: Stage::Placed,
        });
        self.send(caller, output, None)
    }

    /// Reports that the first unanswered call rings, if any waits for an answer.
    pub fn ring(&mut self, party: Party) -> Result<(), OracleError> {
        let now = self.now;
        let host = self.host_mut(party);
        let Some(call) = host.calls.iter().find(|call| call.stage == Stage::Offered) else {
            return Ok(());
        };
        let output = host.engine.ring_at(&call.id, now);
        self.send(party, setup(output)?, None)
    }

    /// Answers the first call that the party got, if any waits for an answer.
    pub fn answer(&mut self, party: Party) -> Result<(), OracleError> {
        self.placed += 1;
        let (now, generation) = (self.now, self.placed);
        let host = self.host_mut(party);
        let Some(call) = host
            .calls
            .iter_mut()
            .find(|call| call.stage == Stage::Offered)
        else {
            return Ok(());
        };
        call.generation = generation;
        let audio = setup(ReachableAddress::new(party.audio(call.line)))?;
        let output = host.engine.answer(&call.id, generation, audio, now);
        self.send(party, setup(output)?, None)
    }

    /// Ends the first call that the party still has, if any.
    pub fn leave(&mut self, party: Party) -> Result<(), OracleError> {
        let now = self.now;
        let host = self.host_mut(party);
        let Some(call) = host.calls.iter_mut().find(|call| call.stage != Stage::Left) else {
            return Ok(());
        };
        let output = if call.stage == Stage::Offered {
            host.engine.reject(&call.id, RejectReason::Busy, now)
        } else {
            host.engine.cancel(&call.id, call.generation, now)
        };
        call.stage = Stage::Left;
        self.send(party, setup(output)?, None)
    }

    /// Whether the party is in exactly one call and someone answered it.
    pub fn connected(&self, party: Party) -> bool {
        let mut active = self.host(party).active();
        active
            .next()
            .is_some_and(|call| call.stage == Stage::Answered)
            && active.next().is_none()
    }

    pub fn idle(&self, party: Party) -> bool {
        self.host(party).active().next().is_none()
    }

    /// Whether the server, and whether a phone, takes the call for answered.
    pub fn sides(&self, dialog: &str) -> (bool, bool) {
        let phone = self.phones.iter().any(|phone| phone.answered(dialog));
        (self.server.answered(dialog), phone)
    }

    /// The number of answered calls that only one side still keeps.
    pub fn abandoned(&self) -> usize {
        Party::ALL
            .into_iter()
            .flat_map(|party| self.host(party).active())
            .filter(|call| matches!(self.sides(&call.dialog), (true, false) | (false, true)))
            .count()
    }

    /// The calls that both sides take for answered.
    pub fn shared(&self) -> Vec<String> {
        self.server
            .active()
            .filter(|call| self.sides(&call.dialog) == (true, true))
            .map(|call| call.dialog.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Network, Party};
    use crate::OracleError;

    #[test]
    fn a_call_that_nobody_ends_leaves_the_hosts_unreleased() -> Result<(), OracleError> {
        let mut network = Network::new(None)?;
        network.rest()?;
        network.place(Party::Phone(0), 0)?;
        assert_eq!(network.rest(), Err(OracleError::CallRetained));
        Ok(())
    }
}
