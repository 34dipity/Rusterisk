use super::{failure, registration::register, wire, ControlError, SocketPair};
use rsipstack::sip::{HeadersExt, Method};
use rusterisk_client::{CallEvent, CallId, CallRequest, CallSnapshot, Client};
use rusterisk_config::Codec;
use rusterisk_sip::{ReachableAddress, Session};
use std::{
    net::{Ipv4Addr, SocketAddr},
    path::Path,
};
use tokio::net::UdpSocket;

pub(crate) fn settings(directory: &Path, count: u8) -> Result<(), ControlError> {
    let mut file = String::from(
        r#"
sip = "127.0.0.1:0"
http = "127.0.0.1:0"
[management]
username = "operator"
password = "test-password"
"#,
    );
    let mut origins = Vec::new();
    let mut destinations = Vec::new();
    for index in 0..count.max(2) {
        let number = 100 + index;
        file.push_str(&format!(
            "[extensions.{number}]\npassword = \"phone-{number}\"\n"
        ));
        if index.is_multiple_of(2) {
            origins.push(number.to_string());
        } else {
            destinations.push(number.to_string());
        }
    }
    file.push_str(&format!(
        r#"
[applications.recovery]
password = "app-password"
originate_from = {origins:?}
destinations = {destinations:?}
media = true
"#
    ));
    std::fs::write(directory.join("rusterisk.toml"), file).map_err(failure)
}

pub(crate) fn client(address: SocketAddr) -> Result<Client, ControlError> {
    Client::new(&format!("http://{address}"), "recovery", "app-password").map_err(failure)
}

pub(crate) async fn current(client: &Client) -> Result<Vec<CallSnapshot>, ControlError> {
    let mut stream = client.events().await.map_err(failure)?;
    let Some(CallEvent::Snapshot { calls }) = stream.next().await.map_err(failure)? else {
        return Err(ControlError::Invalid("Missing active calls"));
    };
    Ok(calls)
}

pub(crate) struct Phone {
    pub signal: UdpSocket,
    pub audio: SocketPair,
    pub target: SocketAddr,
}

impl Phone {
    async fn answer(
        signal: UdpSocket,
        server: SocketAddr,
        number: &str,
    ) -> Result<Self, ControlError> {
        let audio = SocketPair::bind(Ipv4Addr::LOCALHOST.into(), 0, 0).map_err(failure)?;
        let (invite, source) = wire::receive(&signal, Method::Invite).await?;
        assert_eq!(source, server);
        assert_eq!(
            invite.uri.auth.as_ref().map(|auth| auth.user.as_str()),
            Some(number)
        );
        let session = Session::parse(
            std::str::from_utf8(&invite.body).map_err(failure)?,
            &[Codec::Pcmu],
        )
        .map_err(failure)?;
        let local = audio.local_addr().map_err(failure)?;
        let sdp = session
            .answer(ReachableAddress::new(local).map_err(failure)?, 1)
            .map_err(failure)?;
        let contact = signal.local_addr().map_err(failure)?;
        let to = format!(
            "{};tag=desk-{number}",
            invite.to_header().map_err(failure)?.value()
        );
        let headers =
            format!("Contact: <sip:{number}@{contact}>\r\nContent-Type: application/sdp\r\n");
        let answer = wire::reply(&invite, "200 OK", &to, &headers, &sdp)?;
        signal
            .send_to(answer.as_bytes(), source)
            .await
            .map_err(failure)?;
        let (ack, source) = wire::receive(&signal, Method::Ack).await?;
        assert_eq!(source, server);
        assert_eq!(
            ack.call_id_header().map_err(failure)?,
            invite.call_id_header().map_err(failure)?
        );
        Ok(Self {
            signal,
            audio,
            target: session.remote,
        })
    }
}

pub(crate) struct Pair {
    pub id: CallId,
    pub phones: [Phone; 2],
}
impl Pair {
    pub async fn end(self, client: &Client) -> Result<(), ControlError> {
        let [left, right] = self.phones;
        hangup(client, &self.id, [left.signal, right.signal]).await
    }
}

pub(crate) async fn hangup(
    client: &Client,
    id: &CallId,
    [left, right]: [UdpSocket; 2],
) -> Result<(), ControlError> {
    client.end_call(id).await.map_err(failure)?;
    tokio::try_join!(wire::finish_bye(&left), wire::finish_bye(&right))?;
    Ok(())
}

async fn desk(server: SocketAddr, number: &str) -> Result<UdpSocket, ControlError> {
    let signal = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(failure)?;
    let count = register(
        &signal,
        server,
        signal.local_addr().map_err(failure)?,
        number,
        &format!("phone-{number}"),
        1,
        300,
    )
    .await?;
    assert_eq!(count, 1);
    Ok(signal)
}

pub(crate) fn request(pair: u8) -> CallRequest {
    CallRequest {
        from: (100 + 2 * pair).to_string(),
        number: (101 + 2 * pair).to_string(),
    }
}

pub(crate) async fn desks(server: SocketAddr, pair: u8) -> Result<[UdpSocket; 2], ControlError> {
    let request = request(pair);
    let (left, right) =
        tokio::try_join!(desk(server, &request.from), desk(server, &request.number))?;
    Ok([left, right])
}

pub(crate) async fn dial(
    client: &Client,
    server: SocketAddr,
    pair: u8,
) -> Result<Pair, ControlError> {
    ring(client, server, pair, desks(server, pair).await?).await
}

pub(crate) async fn ring(
    client: &Client,
    server: SocketAddr,
    pair: u8,
    [left, right]: [UdpSocket; 2],
) -> Result<Pair, ControlError> {
    let request = request(pair);
    let id = CallId::try_from(format!("pair-{pair}"))?;
    let call = client.originate(&id, &request).await.map_err(failure)?;
    assert_eq!(call.id, id);
    let first = Phone::answer(left, server, &request.from).await?;
    let second = Phone::answer(right, server, &request.number).await?;
    Ok(Pair {
        id,
        phones: [first, second],
    })
}
