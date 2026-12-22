use rusterisk_sip::{Engine, SipError, MAX_MESSAGE};
use std::net::SocketAddr;

pub mod profiles;

const PEER: &str = "127.0.0.1:5098";

fn engine() -> Result<Engine, SipError> {
    Ok(Engine::new(
        profiles::phone("phone", "credential", "line", "alice", "sample")?,
        [7; 32],
    ))
}

fn options(forwards: &str) -> String {
    format!("OPTIONS sip:localhost SIP/2.0\r\nVia: SIP/2.0/UDP {PEER};branch=z9hG4bK-limits;rport\r\nFrom: <sip:caller@localhost>;tag=caller\r\nTo: <sip:line@localhost>\r\nCall-ID: request-limits\r\nCSeq: 1 OPTIONS\r\nMax-Forwards: {forwards}\r\nContent-Length: 0\r\n\r\n")
}

#[test]
fn an_engine_reserves_no_room_for_calls_that_it_has_not_received() {
    assert!(std::mem::size_of::<Engine>() <= 2 * 1024);
}

#[test]
fn a_request_has_at_most_64_headers_and_one_message() -> Result<(), SipError> {
    let peer: SocketAddr = PEER.parse()?;
    let request = options("70");
    let others = request.lines().count() - 2;
    let padded = |extra: &str| {
        request.replace(
            "Content-Length: 0\r\n",
            &format!("{extra}Content-Length: 0\r\n"),
        )
    };
    let headers = |total: usize| padded(&"Subject: x\r\n".repeat(total - others));
    let answered = engine()?.receive(headers(64).as_bytes(), peer, 0)?;
    assert_eq!(answered.datagrams.len(), 1);
    assert!(matches!(
        engine()?.receive(headers(65).as_bytes(), peer, 0),
        Err(SipError::InvalidPacket)
    ));
    let length = |total: usize| {
        let shortest = padded("Subject: \r\n").len();
        padded(&format!("Subject: {}\r\n", "x".repeat(total - shortest)))
    };
    let answered = engine()?.receive(length(MAX_MESSAGE).as_bytes(), peer, 0)?;
    assert_eq!(answered.datagrams.len(), 1);
    assert!(matches!(
        engine()?.receive(length(MAX_MESSAGE + 1).as_bytes(), peer, 0),
        Err(SipError::Capacity)
    ));
    Ok(())
}

#[test]
fn a_request_needs_a_decimal_hop_limit_of_one_octet() -> Result<(), SipError> {
    let peer: SocketAddr = PEER.parse()?;
    for forwards in ["0", "255"] {
        let output = engine()?.receive(options(forwards).as_bytes(), peer, 0)?;
        assert_eq!(output.datagrams.len(), 1, "{forwards}");
    }
    for forwards in ["+5", "256", "5a"] {
        assert!(
            engine()?
                .receive(options(forwards).as_bytes(), peer, 0)
                .is_err(),
            "{forwards}"
        );
    }
    Ok(())
}
