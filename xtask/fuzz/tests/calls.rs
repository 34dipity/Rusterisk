#![cfg(feature = "signaling")]

use rusterisk_input_fuzz::{advertises_only, calls, calls_with, Defect, Exercised, OracleError};

const INVITE: &str = "INVITE sip:line@198.51.100.20:5062 SIP/2.0\r\nVia: SIP/2.0/UDP 198.51.100.15:5060;branch=z9hG4bK-1;rport\r\nFrom: <sip:101@198.51.100.15>;tag=1\r\nTo: <sip:line@198.51.100.20:5062>\r\nContact: <sip:rusterisk@198.51.100.15:5060>\r\n\r\nv=0\r\no=- 1 1 IN IP4 203.0.113.2\r\nc=IN IP4 203.0.113.2\r\nm=audio 10002 RTP/AVP 0\r\n";

fn check(message: &str) -> Result<(), OracleError> {
    advertises_only(
        message.as_bytes(),
        ([198, 51, 100, 15], 5060).into(),
        ([203, 0, 113, 2], 10002).into(),
    )
}

#[test]
fn a_message_names_only_the_addresses_that_reach_the_server() {
    assert_eq!(check(INVITE), Ok(()));
    for (from, to) in [
        ("UDP 198.51.100.15:5060", "UDP 0.0.0.0:5060"),
        ("<sip:101@198.51.100.15>", "<sip:101@0.0.0.0>"),
        (
            "<sip:rusterisk@198.51.100.15:5060>",
            "<sip:rusterisk@0.0.0.0:5060>",
        ),
        (
            "<sip:rusterisk@198.51.100.15:5060>",
            "<sip:rusterisk@192.0.2.15:5060>",
        ),
        (
            "<sip:rusterisk@198.51.100.15:5060>",
            "<sip:rusterisk@198.51.100.15:5061>",
        ),
        ("o=- 1 1 IN IP4 203.0.113.2", "o=- 1 1 IN IP4 0.0.0.0"),
        ("c=IN IP4 203.0.113.2", "c=IN IP4 198.51.100.15"),
        ("m=audio 10002", "m=audio 0"),
        ("Contact: <sip:rusterisk@198.51.100.15:5060>", "Contact: *"),
    ] {
        let message = INVITE.replace(from, to);
        assert_ne!(message, INVITE, "{from}");
        assert_eq!(check(&message), Err(OracleError::Advertised), "{to}");
    }
}

#[test]
fn a_call_in_each_direction_outlasts_every_timer_and_ends_from_either_side() {
    assert!(matches!(calls(b""), Ok(run) if run.completed == 8));
}

const CONTACT: &str = "Contact: <sip:rusterisk@198.51.100.15:5060>";
const WILDCARD: &str = "Contact: <sip:rusterisk@0.0.0.0:5060>";

#[test]
fn a_wildcard_contact_fails_before_any_phone_receives_it() {
    let written = Defect::Written(CONTACT, WILDCARD);
    assert_eq!(calls_with(b"", Some(written)), Err(OracleError::Advertised));
}

#[test]
fn a_call_fails_if_the_phone_cannot_reach_the_received_contact() {
    for other in [WILDCARD, "Contact: <sip:rusterisk@198.51.100.99:5060>"] {
        let carried = Defect::Carried(CONTACT, other);
        assert_eq!(calls_with(b"", Some(carried)), Err(OracleError::CallLost));
    }
}

// A step packs an operation into its high half and an operand into its low half.
const NEXT: u8 = 0x00;
const DELIVER: u8 = 0x10;
const LOSE: u8 = 0x20;
const REPEAT: u8 = 0x30;
const WAIT_TWO_SECONDS: u8 = 0x58;
const WAIT_ONE_MINUTE: u8 = 0x7e;
const PHONE_CALLS: u8 = 0x80;
const GATEWAY_CALLS: u8 = 0x81;
const SERVER_CALLS: u8 = 0x90;
const SERVER_CALLS_PHONE: u8 = 0x91;
const SERVER_ANSWERS: u8 = 0xa0;
const PHONE_ANSWERS: u8 = 0xb0;
const GATEWAY_ANSWERS: u8 = 0xb1;
const GATEWAY_RINGS: u8 = 0xc3;
const SERVER_LEAVES: u8 = 0xd0;
const PHONE_LEAVES: u8 = 0xe0;
const GATEWAY_LEAVES: u8 = 0xe1;
const PHONE_REGISTERS: u8 = 0xf0;

#[test]
fn a_call_survives_a_lost_acknowledgment() {
    let steps = [
        PHONE_CALLS,
        DELIVER,
        SERVER_ANSWERS,
        NEXT,
        LOSE,
        WAIT_TWO_SECONDS,
        DELIVER,
    ];
    assert!(matches!(calls(&steps), Ok(run) if run.lost == 1 && run.survived == 1));
}

#[test]
fn a_repeated_packet_changes_nothing() {
    let steps = [
        PHONE_CALLS,
        REPEAT,
        DELIVER,
        SERVER_ANSWERS,
        REPEAT,
        DELIVER,
        REPEAT,
    ];
    assert!(matches!(calls(&steps), Ok(run) if run.repeated == 2 && run.survived == 1));
}

#[test]
fn a_call_ends_on_both_sides_though_the_network_loses_the_first_goodbye() {
    for (place, answer) in [
        (PHONE_CALLS, SERVER_ANSWERS),
        (GATEWAY_CALLS, SERVER_ANSWERS),
        (SERVER_CALLS, GATEWAY_ANSWERS),
    ] {
        for leave in [SERVER_LEAVES, PHONE_LEAVES, GATEWAY_LEAVES] {
            let run = calls(&[place, DELIVER, answer, DELIVER, leave, LOSE]);
            let unrelated = match leave {
                PHONE_LEAVES => place != PHONE_CALLS,
                GATEWAY_LEAVES => place == PHONE_CALLS,
                _ => false,
            };
            assert!(
                matches!(run, Ok(run) if run.lost == usize::from(!unrelated)
                    && run.survived == usize::from(unrelated)
                    && run.abandoned == 0),
                "{place:x} {leave:x} {run:?}"
            );
        }
    }
}

#[test]
fn the_server_calls_a_phone_only_after_it_registers() {
    let call = [SERVER_CALLS_PHONE, DELIVER, PHONE_ANSWERS, DELIVER];
    assert!(matches!(calls(&call), Ok(run) if run.survived == 0));
    let registered = [[PHONE_REGISTERS, LOSE, WAIT_TWO_SECONDS, DELIVER], call].concat();
    let run = calls(&registered);
    assert!(
        matches!(run, Ok(run) if run.survived == 1 && run.registered == 1),
        "{run:?}"
    );
}

#[test]
fn one_side_keeps_a_call_only_after_a_long_outage() {
    let mut steps = [
        PHONE_CALLS,
        DELIVER,
        SERVER_ANSWERS,
        DELIVER,
        SERVER_LEAVES,
        WAIT_ONE_MINUTE,
    ]
    .to_vec();
    steps.extend([LOSE; 16]);
    let run = calls(&steps);
    assert!(
        matches!(run, Ok(run) if run.survived == 0 && run.abandoned == 1),
        "{run:?}"
    );
}

#[test]
fn a_ringing_call_outlasts_every_retransmission() {
    let steps = [
        SERVER_CALLS,
        DELIVER,
        GATEWAY_RINGS,
        DELIVER,
        WAIT_ONE_MINUTE,
        DELIVER,
        GATEWAY_ANSWERS,
        DELIVER,
    ];
    let run = calls(&steps);
    assert!(
        matches!(run, Ok(run) if run.survived == 1 && run.rang == 1),
        "{run:?}"
    );
}

/// Yields the same steps on every run.
fn steps(seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..96)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[4]
        })
        .collect()
}

#[test]
fn every_host_recovers_from_any_order_of_steps() {
    let mut seen = Exercised::default();
    for seed in 1..=100 {
        let steps = steps(seed);
        let run = calls(&steps);
        assert!(
            matches!(run, Ok(run) if run.completed == 8),
            "{seed} {run:?} {steps:02x?}"
        );
        let run = run.unwrap_or_default();
        seen.survived += run.survived;
        seen.lost += run.lost;
        seen.repeated += run.repeated;
        seen.damaged += run.damaged;
    }
    for count in [seen.survived, seen.lost, seen.repeated, seen.damaged] {
        assert!(count > 0, "{seen:?}");
    }
}
