// Measures one thread that owns the SIP engine and the control decisions.
// Each turn takes one input through the engine, the control decision, and the engine work that the decision asks for.
use crate::control::CallSettings;
use crate::{
    CallKey, Control, ControlError, Effect, IncomingCall, IncomingTarget, Milestone, Signal,
};
use rsipstack::sip::{
    headers::{
        auth::{Algorithm, AuthQop},
        typed::WwwAuthenticate,
    },
    services::DigestGenerator,
    Method, Uri,
};
use rusterisk_api::ChannelId;
use rusterisk_config::Config;
use rusterisk_sip::{Engine, PreparedEngineConfiguration, SipEvent};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

const CHANNELS: usize = 64;
const PAIRS: usize = CHANNELS / 2;
const STAMP: &str = "2026-11-24T00:00:00.000+0000";

fn failure(error: impl std::fmt::Display) -> ControlError {
    ControlError::Adapter(error.to_string())
}

// One trunk sends calls to distinct office numbers.
fn configuration(revision: usize) -> Result<Config, ControlError> {
    let mut objects = String::from(
        "sip = '127.0.0.1:5060'
        [trunks.trunk]
        username = 'trunk'
        password = 'password'
        contact = 'sip:trunk@127.0.0.1:5090'
",
    );
    for index in 0..CHANNELS {
        let number = 100 + index;
        objects.push_str(&format!(
            "[extensions.{number}]\nusername = 'phone{index}'\npassword = 'secret-{revision}'\n[[routes]]\nfrom = ['trunk']\nnumber = '{number}'\ndestination = '{number}'\n"
        ));
    }
    let mut config = Config::from_toml(&objects).map_err(failure)?;
    for (index, aor) in config.aors.iter_mut().take(CHANNELS).enumerate() {
        aor.contact = Some(format!("sip:phone{index}@{}", peer(index + CHANNELS)?));
    }
    Ok(config)
}

fn peer(index: usize) -> Result<SocketAddr, ControlError> {
    let port = u16::try_from(20_000 + index).map_err(failure)?;
    Ok(SocketAddr::from(([127, 0, 0, 1], port)))
}

fn invite(index: usize, peer: SocketAddr, sequence: u32, authorization: &str) -> String {
    let number = 100 + index;
    let body = format!("v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=call\r\nc=IN IP4 127.0.0.1\r\nt=0 0\r\nm=audio {} RTP/AVP 0\r\na=sendrecv\r\n", 30_000 + index * 2);
    format!("INVITE sip:{number}@localhost SIP/2.0\r\nVia: SIP/2.0/UDP {peer};branch=z9hG4bK-invite-{index}-{sequence};rport\r\nFrom: <sip:caller{index}@localhost>;tag=caller-{index}\r\nTo: <sip:{number}@localhost>\r\nCall-ID: combined-{index}\r\nCSeq: {sequence} INVITE\r\nContact: <sip:caller{index}@{peer}>\r\nMax-Forwards: 70\r\n{authorization}Content-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}

// The digest answer of the calling endpoint to a challenge.
fn authorization(challenge: &[u8], number: usize) -> Result<String, ControlError> {
    let challenge = std::str::from_utf8(challenge)
        .map_err(failure)?
        .lines()
        .find_map(|line| line.strip_prefix("WWW-Authenticate: "))
        .ok_or(ControlError::Invalid("The engine sent no challenge header"))?;
    let challenge = WwwAuthenticate::parse(challenge).map_err(failure)?;
    let uri = Uri::try_from(format!("sip:{number}@localhost")).map_err(failure)?;
    let qop = AuthQop::Auth {
        cnonce: "combined".into(),
        nc: 1,
    };
    let digest = DigestGenerator {
        username: "trunk",
        password: "password",
        nonce: &challenge.nonce,
        uri: &uri,
        realm: &challenge.realm,
        method: &Method::Invite,
        qop: Some(&qop),
        algorithm: Algorithm::Md5,
    }
    .compute();
    Ok(format!("Authorization: Digest username=\"trunk\", realm=\"{}\", nonce=\"{}\", uri=\"sip:{number}@localhost\", response=\"{digest}\", algorithm=MD5, qop=auth, cnonce=\"combined\", nc=00000001\r\n", challenge.realm, challenge.nonce))
}

// A request inside the dialog that the answer established.
fn in_dialog(
    answer: &[u8],
    method: &str,
    sequence: u32,
    peer: SocketAddr,
    number: usize,
) -> Result<Vec<u8>, ControlError> {
    let answer = std::str::from_utf8(answer).map_err(failure)?;
    let header = |name: &str| {
        answer
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .ok_or(ControlError::Invalid("The answer lacks a dialog header"))
    };
    Ok(format!("{method} sip:{number}@127.0.0.1:5060 SIP/2.0\r\nVia: SIP/2.0/UDP {peer};branch=z9hG4bK-{method}-{sequence}-{};rport\r\nFrom: {}\r\nTo: {}\r\nCall-ID: {}\r\nCSeq: {sequence} {method}\r\nMax-Forwards: 70\r\nContent-Length: 0\r\n\r\n", peer.port(), header("From: ")?, header("To: ")?, header("Call-ID: ")?).into_bytes())
}

fn peer_answer(packet: &rusterisk_sip::Datagram, index: usize) -> Result<String, ControlError> {
    use rsipstack::sip::{HeadersExt, SipMessage};
    let SipMessage::Request(invite) =
        SipMessage::try_from(packet.bytes.as_slice()).map_err(failure)?
    else {
        return Err(ControlError::Invalid("Expected the destination INVITE"));
    };
    let body = rusterisk_sip::Session::parse(
        std::str::from_utf8(&invite.body).map_err(failure)?,
        &[rusterisk_config::Codec::Pcmu],
    )
    .map_err(failure)?
    .answer(
        SocketAddr::new(
            packet.peer.ip(),
            u16::try_from(32_000 + index * 2).map_err(failure)?,
        ),
        1,
    )
    .map_err(failure)?;
    Ok(format!(
        "SIP/2.0 200 OK\r\nVia: {}\r\nFrom: {}\r\nTo: {};tag=phone\r\nCall-ID: {}\r\nCSeq: {}\r\nContact: <sip:phone@{}>\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{body}",
        invite.top_via_header().map_err(failure)?.value(),
        invite.from_header().map_err(failure)?.value(),
        invite.to_header().map_err(failure)?.value(),
        invite.call_id_header().map_err(failure)?.value(),
        invite.cseq_header().map_err(failure)?.value(),
        packet.peer, body.len()
    ))
}

struct Call {
    peer: SocketAddr,
    bye: Vec<u8>,
}

struct Combined {
    engine: Engine,
    control: Control,
    calls: Vec<Call>,
}

struct Turn {
    input: &'static str,
    elapsed: Duration,
}

impl Combined {
    // Answers every channel and bridges the channels in pairs, and records the turn of each input.
    fn established(turns: &mut Vec<Turn>) -> Result<Self, ControlError> {
        let config = configuration(1)?;
        let mut engine = Engine::new(config.clone(), [7; 32]);
        let mut control = Control::with_configuration(CHANNELS, &config);
        let mut calls = Vec::with_capacity(PAIRS);
        for index in 0..PAIRS {
            let peer = peer(index)?;
            let now = u64::try_from(index).map_err(failure)?;
            let initial = invite(index, peer, 1, "");
            let started = Instant::now();
            let challenged = engine
                .receive(initial.as_bytes(), peer, now)
                .map_err(failure)?;
            turns.push(Turn {
                input: "challenge",
                elapsed: started.elapsed(),
            });
            let challenge = challenged
                .datagrams
                .first()
                .ok_or(ControlError::Invalid("The engine sent no challenge"))?;
            let authorization = authorization(&challenge.bytes, 100 + index)?;
            let acknowledged =
                std::str::from_utf8(&in_dialog(&challenge.bytes, "ACK", 1, peer, 100 + index)?)
                    .map_err(failure)?
                    .replace(
                        &format!("z9hG4bK-ACK-1-{}", peer.port()),
                        &format!("z9hG4bK-invite-{index}-1"),
                    );
            let started = Instant::now();
            engine
                .receive(acknowledged.as_bytes(), peer, now)
                .map_err(failure)?;
            turns.push(Turn {
                input: "challenge acknowledgment",
                elapsed: started.elapsed(),
            });
            let invitation = invite(index, peer, 2, &authorization);
            let started = Instant::now();
            let offered = engine
                .receive(invitation.as_bytes(), peer, now)
                .map_err(failure)?;
            let Some(SipEvent::Incoming {
                id,
                endpoint,
                caller,
                context,
                extension,
                ..
            }) = offered.events.into_iter().next()
            else {
                return Err(ControlError::Invalid("The engine refused an invitation"));
            };
            let id = ChannelId::try_from(id)?;
            let route = config
                .phone_routes()
                .and_then(|routes| routes.lookup(&endpoint, &extension))
                .ok_or(ControlError::Invalid("Missing incoming number"))?;
            control.incoming(
                IncomingCall {
                    id: id.clone(),
                    endpoint,
                    caller,
                    context,
                    extension,
                    target: IncomingTarget::Dialplan,
                },
                STAMP,
            )?;
            let key = control.key(&id)?;
            let local = SocketAddr::from((
                [127, 0, 0, 1],
                u16::try_from(40_000 + index * 2).map_err(failure)?,
            ));
            let dial = control.ring_number(&key, route.destination, now, STAMP)?;
            let [Effect::Start {
                key: destination,
                caller,
                endpoint,
                ..
            }] = dial.effects.as_slice()
            else {
                return Err(ControlError::Invalid("Expected one destination"));
            };
            let outgoing = engine
                .originate(
                    rusterisk_sip::Outbound {
                        id: destination.id.to_string(),
                        generation: destination.generation,
                        endpoint: endpoint.trim_start_matches("PJSIP/").into(),
                        caller: caller.clone(),
                        local_rtp: SocketAddr::new(
                            local.ip(),
                            u16::try_from(42_000 + index * 2).map_err(failure)?,
                        ),
                    },
                    now,
                )
                .map_err(failure)?;
            turns.push(Turn {
                input: "invitation and dial",
                elapsed: started.elapsed(),
            });
            let packet = outgoing.datagrams.first().ok_or(ControlError::Capacity)?;
            let response = peer_answer(packet, index)?;
            let started = Instant::now();
            let accepted = engine
                .receive(response.as_bytes(), packet.peer, now)
                .map_err(failure)?;
            let [SipEvent::Answered { id, generation, .. }] = accepted.events.as_slice() else {
                return Err(ControlError::Invalid("Expected the phone to answer"));
            };
            assert_eq!(id, destination.id.as_str());
            assert_eq!(*generation, destination.generation);
            let outcome = control.signal_at(
                Signal::Milestone {
                    key: destination.clone(),
                    milestone: Milestone::Answered,
                },
                STAMP,
                now,
            )?;
            let [Effect::Answer { key: requested }] = outcome.effects.as_slice() else {
                return Err(ControlError::Invalid("Control did not request an answer"));
            };
            let answered = engine
                .answer(requested.id.as_str(), requested.generation, local, now)
                .map_err(failure)?;
            let mut events = answered.events.into_iter();
            let (
                Some(SipEvent::Answered {
                    id,
                    generation,
                    session,
                }),
                None,
            ) = (events.next(), events.next())
            else {
                return Err(ControlError::Invalid(
                    "The engine did not confirm the answer",
                ));
            };
            let answered_key = CallKey {
                id: ChannelId::try_from(id)?,
                generation,
            };
            control.signal(
                Signal::PeerDirection {
                    key: answered_key.clone(),
                    direction: crate::signaling::peer_direction(session.direction),
                },
                STAMP,
            )?;
            if let Some(format) = session.telephone {
                control.signal(
                    Signal::DtmfReady {
                        key: answered_key.clone(),
                        events: format.events(),
                    },
                    STAMP,
                )?;
            }
            control.signal(
                Signal::Milestone {
                    key: answered_key,
                    milestone: Milestone::Answered,
                },
                STAMP,
            )?;
            turns.push(Turn {
                input: "answer and bridge",
                elapsed: started.elapsed(),
            });
            assert!(control.talking_bridge(&key).is_some());
            assert_eq!(
                control.talking_bridge(&key),
                control.talking_bridge(destination)
            );
            let answer = answered
                .datagrams
                .first()
                .ok_or(ControlError::Invalid("The engine sent no answer"))?
                .bytes
                .clone();
            let acknowledged = in_dialog(&answer, "ACK", 2, peer, 100 + index)?;
            let started = Instant::now();
            let acknowledgment = engine.receive(&acknowledged, peer, now).map_err(failure)?;
            turns.push(Turn {
                input: "answer acknowledgment",
                elapsed: started.elapsed(),
            });
            assert!(acknowledgment.events.is_empty());
            calls.push(Call {
                peer,
                bye: in_dialog(&answer, "BYE", 3, peer, 100 + index)?,
            });
        }
        assert_eq!(
            control.call_slots().active,
            u64::try_from(CHANNELS).map_err(failure)?
        );
        Ok(Self {
            engine,
            control,
            calls,
        })
    }

    // One incoming hangup releases both dialogs.
    fn hangup(&mut self, index: usize, now: u64) -> Result<Turn, ControlError> {
        let call = self.calls.get(index).ok_or(ControlError::Capacity)?;
        let started = Instant::now();
        let output = self
            .engine
            .receive(&call.bye, call.peer, now)
            .map_err(failure)?;
        let mut ended = 0;
        for event in output.events {
            if let SipEvent::Ended {
                id,
                generation,
                cause,
            } = event
            {
                let key = CallKey {
                    id: ChannelId::try_from(id)?,
                    generation,
                };
                let outcome = self
                    .control
                    .signal(Signal::Terminated { key, cause }, STAMP)?;
                for effect in outcome.effects {
                    if let Effect::Release { key } = effect {
                        self.engine
                            .cancel(key.id.as_str(), key.generation, now)
                            .map_err(failure)?;
                        ended += 1;
                    }
                }
            }
        }
        let elapsed = started.elapsed();
        if ended != 2 {
            return Err(ControlError::Invalid(
                "A hangup did not release both channels",
            ));
        }
        Ok(Turn {
            input: "hangup",
            elapsed,
        })
    }

    // One decision ends every call, and the engine releases each of them in the same turn.
    fn shutdown(&mut self, now: u64) -> Result<Turn, ControlError> {
        let started = Instant::now();
        let outcome = self.control.shutdown(STAMP)?;
        let mut released = 0;
        for effect in outcome.effects {
            if let Effect::Release { key } = effect {
                self.engine
                    .cancel(key.id.as_str(), key.generation, now)
                    .map_err(failure)?;
                released += 1;
            }
        }
        let elapsed = started.elapsed();
        if released != CHANNELS {
            return Err(ControlError::Invalid(
                "A shutdown did not release every channel",
            ));
        }
        Ok(Turn {
            input: "shutdown",
            elapsed,
        })
    }

    // The loader task parses and prepares the replacement, and the owner validates and commits it.
    fn reload(
        &mut self,
        revision: usize,
        shutdown: Option<u64>,
        turns: &mut Vec<Turn>,
    ) -> Result<(), ControlError> {
        let replacement = configuration(revision)?;
        let prepared =
            PreparedEngineConfiguration::prepare(replacement.clone()).map_err(failure)?;
        let settings = CallSettings::configured(&replacement);
        let generation = self.control.configuration_generation();
        let started = Instant::now();
        let candidate = self.control.prepare_configuration(replacement, settings)?;
        let (input, started) = if let Some(now) = shutdown {
            turns.push(Turn {
                input: "stage reload",
                elapsed: started.elapsed(),
            });
            turns.push(self.shutdown(now)?);
            assert_eq!(self.control.configuration_generation(), generation);
            ("publish reload", Instant::now())
        } else {
            ("reload", started)
        };
        self.control.commit_configuration(candidate)?;
        self.engine.publish_configuration(prepared);
        turns.push(Turn {
            input,
            elapsed: started.elapsed(),
        });
        assert_ne!(self.control.configuration_generation(), generation);
        Ok(())
    }
}

// Every channel starts, answers, and joins a bridge.
// The first group reloads halfway through individual hangups.
// The second group completes a reload with every call active and shuts down during the next reload.
fn trial() -> Result<Vec<Turn>, ControlError> {
    let mut turns = Vec::with_capacity(PAIRS * 11 + 4);
    let mut combined = Combined::established(&mut turns)?;
    for index in 0..PAIRS {
        if index == PAIRS / 2 {
            combined.reload(2, None, &mut turns)?;
        }
        turns.push(combined.hangup(index, 1000)?);
    }
    let mut ended = Combined::established(&mut turns)?;
    ended.reload(2, None, &mut turns)?;
    ended.reload(3, Some(2000), &mut turns)?;
    Ok(turns)
}

// The turn time that a share of the turns stays within.
fn percentile(mut values: Vec<Duration>, share: usize) -> Option<Duration> {
    values.sort_unstable();
    let index = (values.len() * share / 100).min(values.len().checked_sub(1)?);
    values.get(index).copied()
}

fn longest(turns: &[Turn]) -> Option<&Turn> {
    turns.iter().max_by_key(|turn| turn.elapsed)
}

fn median(mut values: Vec<Duration>) -> Option<Duration> {
    values.sort_unstable();
    values.get(values.len() / 2).copied()
}

#[test]
fn a_trial_times_each_input_and_shuts_down_during_a_staged_reload() -> Result<(), ControlError> {
    let turns = trial()?;
    for (input, count) in [
        ("challenge", PAIRS * 2),
        ("challenge acknowledgment", PAIRS * 2),
        ("invitation and dial", PAIRS * 2),
        ("answer and bridge", PAIRS * 2),
        ("answer acknowledgment", PAIRS * 2),
        ("hangup", PAIRS),
        ("reload", 2),
        ("stage reload", 1),
        ("publish reload", 1),
        ("shutdown", 1),
    ] {
        assert_eq!(
            turns.iter().filter(|turn| turn.input == input).count(),
            count,
            "{input}"
        );
    }
    assert!(
        matches!(turns.as_slice(), [.., reload, stage, shutdown, publish] if reload.input == "reload" && stage.input == "stage reload" && shutdown.input == "shutdown" && publish.input == "publish reload")
    );
    Ok(())
}

// Run with `--ignored --nocapture` in a release build to read the measurement.
#[test]
#[ignore = "a measurement, which the decision record reads from a release build"]
fn measure_the_longest_combined_turn_in_five_trials() -> Result<(), ControlError> {
    let mut maxima = Vec::with_capacity(5);
    for number in 1..=5 {
        let turns = trial()?;
        let longest = longest(&turns).ok_or(ControlError::Capacity)?;
        let typical = median(turns.iter().map(|turn| turn.elapsed).collect())
            .ok_or(ControlError::Capacity)?;
        let tail = percentile(turns.iter().map(|turn| turn.elapsed).collect(), 99)
            .ok_or(ControlError::Capacity)?;
        let shutdown = turns
            .iter()
            .find(|turn| turn.input == "shutdown")
            .map(|turn| turn.elapsed)
            .ok_or(ControlError::Capacity)?;
        println!(
            "trial {number}: longest {:?} ({}), 99th percentile {tail:?}, median {typical:?}, shutdown {shutdown:?}, turns {}",
            longest.elapsed,
            longest.input,
            turns.len()
        );
        maxima.push(longest.elapsed);
    }
    let decided = median(maxima).ok_or(ControlError::Capacity)?;
    println!("median of the trial maxima: {decided:?}");
    Ok(())
}
