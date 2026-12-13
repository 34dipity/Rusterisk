use super::failure;
use rsipstack::sip::{HeadersExt, Method, Request, SipMessage};
use rusterisk_server::ControlError;
use rusterisk_test_support::Wait;
use std::net::SocketAddr;
use tokio::net::UdpSocket;

pub(crate) async fn receive(
    socket: &UdpSocket,
    expected: Method,
) -> Result<(Request, SocketAddr), ControlError> {
    receive_within(socket, expected, Wait::Ready).await
}

pub(crate) async fn receive_within(
    socket: &UdpSocket,
    expected: Method,
    limit: Wait,
) -> Result<(Request, SocketAddr), ControlError> {
    let mut bytes = vec![0; 16385];
    let (size, peer) = limit
        .bounded(socket.recv_from(&mut bytes))
        .await
        .map_err(|_| failure(format!("Timed out waiting for SIP {expected}")))?
        .map_err(failure)?;
    match SipMessage::try_from(&bytes[..size]).map_err(failure)? {
        SipMessage::Request(request) if request.method == expected => Ok((request, peer)),
        SipMessage::Request(request) => Err(failure(format!(
            "Expected SIP {expected}, received {}",
            request.method
        ))),
        SipMessage::Response(response) => Err(failure(format!(
            "Expected SIP {expected}, received response {}",
            response.status_code.code()
        ))),
    }
}

pub(crate) fn reply(
    request: &Request,
    status: &str,
    to: &str,
    headers: &str,
    body: &str,
) -> Result<String, ControlError> {
    Ok(format!("SIP/2.0 {status}\r\nVia: {}\r\nFrom: {}\r\nTo: {to}\r\nCall-ID: {}\r\nCSeq: {}\r\n{headers}Content-Length: {}\r\n\r\n{body}",
        request.top_via_header().map_err(failure)?.value(),
        request.from_header().map_err(failure)?.value(),
        request.call_id_header().map_err(failure)?.value(),
        request.cseq_header().map_err(failure)?.value(),
        body.len(),
    ))
}

pub(crate) async fn response(signal: &UdpSocket) -> Result<rsipstack::sip::Response, ControlError> {
    let mut bytes = vec![0; 16385];
    let (size, _) = Wait::Ready
        .bounded(signal.recv_from(&mut bytes))
        .await
        .map_err(failure)?
        .map_err(failure)?;
    match SipMessage::try_from(&bytes[..size]).map_err(failure)? {
        SipMessage::Response(response) => Ok(response),
        SipMessage::Request(_) => Err(ControlError::Invalid("Expected a signaling response")),
    }
}

pub(crate) async fn finish_bye(socket: &UdpSocket) -> Result<(), ControlError> {
    let mut bytes = vec![0; 16385];
    for _ in 0..4 {
        let (size, peer) = Wait::Ready
            .bounded(socket.recv_from(&mut bytes))
            .await
            .map_err(failure)?
            .map_err(failure)?;
        let SipMessage::Request(request) = SipMessage::try_from(&bytes[..size]).map_err(failure)?
        else {
            return Err(ControlError::Invalid("Expected dialog request"));
        };
        if request.method == Method::Ack {
            continue;
        }
        assert_eq!(request.method, Method::Bye);
        let reply = format!("SIP/2.0 200 OK\r\nVia: {}\r\nFrom: {}\r\nTo: {}\r\nCall-ID: {}\r\nCSeq: {}\r\nContent-Length: 0\r\n\r\n", request.top_via_header().map_err(failure)?.value(), request.from_header().map_err(failure)?.value(), request.to_header().map_err(failure)?.value(), request.call_id_header().map_err(failure)?.value(), request.cseq_header().map_err(failure)?.value());
        socket
            .send_to(reply.as_bytes(), peer)
            .await
            .map_err(failure)?;
        return Ok(());
    }
    Err(ControlError::Invalid("Expected dialog hangup"))
}
