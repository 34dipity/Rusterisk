use crate::{
    advertised,
    network::{Network, Party},
    OracleError,
};
use std::net::SocketAddr;

/// Checks that a message names only the two addresses that reach its sender.
pub fn advertises_only(
    message: &[u8],
    signaling: SocketAddr,
    audio: SocketAddr,
) -> Result<(), OracleError> {
    let addresses = std::str::from_utf8(message)
        .ok()
        .and_then(advertised::read)
        .ok_or(OracleError::Advertised)?;
    for address in addresses {
        let expected = match address.field {
            "o=" | "c=" => audio,
            _ => signaling,
        };
        if address.ip != expected.ip() || address.port.is_some_and(|port| port != expected.port()) {
            return Err(OracleError::Advertised);
        }
    }
    Ok(())
}

/// What the network exercised in one run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Exercised {
    /// Calls on the repaired network that outlasted every timer.
    pub completed: usize,
    /// Calls from the steps that outlasted every timer after the repair.
    pub survived: usize,
    /// Calls that only one side still keeps after the repair.
    pub abandoned: usize,
    pub lost: usize,
    pub repeated: usize,
    pub damaged: usize,
    pub registered: usize,
    /// Calls whose caller heard the other side ring.
    pub rang: usize,
}

/// Longer than the 32 seconds that a server waits for an acknowledgment.
const HOLD: u64 = 40_000;

/// The most steps that one input takes.
const MAX_STEPS: usize = 128;

/// A defect that a test plants in the messages of the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Defect {
    /// The server writes the second text instead of the first.
    Written(&'static str, &'static str),
    /// A message changes only after the oracle read it, so the call itself has to reveal the change.
    Carried(&'static str, &'static str),
}

/// Drives calls between the server and two phones.
pub fn calls(bytes: &[u8]) -> Result<Exercised, OracleError> {
    calls_with(bytes, None)
}

/// Drives the same calls with a planted defect, which every run has to refuse.
pub fn calls_with(bytes: &[u8], defect: Option<Defect>) -> Result<Exercised, OracleError> {
    let mut network = Network::new(defect)?;
    for &byte in bytes.iter().take(MAX_STEPS) {
        step(&mut network, byte)?;
    }
    let mut run = Exercised {
        lost: network.lost,
        repeated: network.repeated,
        damaged: network.damaged,
        registered: network.registrations(),
        rang: network.rang,
        survived: survivors(&mut network)?,
        abandoned: network.abandoned(),
        ..Exercised::default()
    };
    network.settle()?;
    for (caller, line) in [
        (Party::Phone(0), 0),
        (Party::Phone(1), 1),
        (Party::Server, 0),
        (Party::Server, 1),
    ] {
        for leaving in [caller, caller.other(line)] {
            network.rest()?;
            network.register()?;
            network.deliver_all()?;
            complete(&mut network, caller, line, leaving)?;
            run.completed += 1;
        }
    }
    network.rest()?;
    Ok(run)
}

/// Reads an operation from the high half of a byte and its operand from the low half.
fn step(network: &mut Network, byte: u8) -> Result<(), OracleError> {
    let operand = byte & 15;
    let position = usize::from(operand);
    let line = position % 2;
    match byte >> 4 {
        0 => network.deliver_one(position),
        1 => network.deliver_all(),
        2 => {
            network.lose(position);
            Ok(())
        }
        3 => network.repeat(position),
        4 => {
            network.damage(position);
            Ok(())
        }
        5 => network.wait(u64::from(operand) * 250),
        6 => network.wait_for_deadline(),
        7 => network.wait((u64::from(operand) + 1) * 4_000),
        8 => network.place(Party::Phone(line), line),
        9 => network.place(Party::Server, 1 - line),
        10 => network.answer(Party::Server),
        11 => network.answer(Party::Phone(line)),
        12 if operand & 2 == 0 => network.ring(Party::Server),
        12 => network.ring(Party::Phone(line)),
        13 => network.leave(Party::Server),
        14 => network.leave(Party::Phone(line)),
        _ => network.register(),
    }
}

/// Repairs the network and counts the answered calls that both sides still keep after the timers.
/// A side that gave up has told the other, so the two sides never disagree.
fn survivors(network: &mut Network) -> Result<usize, OracleError> {
    let shared = network.shared();
    network.hold(HOLD)?;
    let mut survived = 0;
    for dialog in shared {
        match network.sides(&dialog) {
            (true, true) => survived += 1,
            (false, false) => {}
            (true, false) | (false, true) if network.damaged > 0 => {}
            (true, false) | (false, true) => return Err(OracleError::CallLost),
        }
    }
    Ok(survived)
}

/// Places one call, answers it, and expects it to last until one side hangs up.
fn complete(
    network: &mut Network,
    caller: Party,
    line: usize,
    leaving: Party,
) -> Result<(), OracleError> {
    let callee = caller.other(line);
    network.place(caller, line)?;
    network.deliver_all()?;
    network.answer(callee)?;
    network.hold(HOLD)?;
    if !network.connected(caller) || !network.connected(callee) {
        return Err(OracleError::CallLost);
    }
    network.leave(leaving)?;
    network.deliver_all()?;
    if !network.idle(caller) || !network.idle(callee) {
        return Err(OracleError::CallRetained);
    }
    Ok(())
}
