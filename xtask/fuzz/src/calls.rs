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
    pub lost: usize,
}

/// Longer than the 32 seconds that a server waits for an acknowledgment.
const HOLD: u64 = 40_000;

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
pub fn calls_with(_bytes: &[u8], defect: Option<Defect>) -> Result<Exercised, OracleError> {
    let mut network = Network::new(defect)?;
    let mut run = Exercised::default();
    for (caller, line) in [
        (Party::Phone(0), 0),
        (Party::Phone(1), 1),
        (Party::Server, 1),
    ] {
        for leaving in [caller, caller.other(line)] {
            network.rest()?;
            complete(&mut network, caller, line, leaving)?;
            run.completed += 1;
        }
    }
    network.rest()?;
    Ok(run)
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
    network.hang_up(leaving)?;
    network.deliver_all()?;
    if !network.idle(caller) || !network.idle(callee) {
        return Err(OracleError::CallRetained);
    }
    Ok(())
}
