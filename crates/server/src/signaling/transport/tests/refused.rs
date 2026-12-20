use super::{failure, network, stream_config, Config, ControlError, Datagram, Input, Network};
use rusterisk_sip::MAX_MESSAGE;
use rusterisk_test_support::Wait;
use std::net::{Ipv4Addr, SocketAddr};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
};

const REPLY: &[u8] = b"SIP/2.0 200 OK\r\nContent-Length: 0\r\n\r\n";

fn datagram_config() -> Result<Config, ControlError> {
    let mut config = stream_config()?;
    config.transports[0].protocol = rusterisk_config::Protocol::Udp;
    Ok(config)
}

async fn deliver(
    network: &mut Network,
    peer: &UdpSocket,
    lost: Datagram,
) -> Result<(), ControlError> {
    assert!(network.send_packet(0, lost).await?);
    let address = peer.local_addr().map_err(failure)?;
    let reply = Datagram::new(address, REPLY.to_vec());
    assert!(network.send_packet(0, reply).await?);
    let mut bytes = [0; 128];
    let size = Wait::Ready
        .bounded(peer.recv(&mut bytes))
        .await
        .map_err(failure)?
        .map_err(failure)?;
    assert_eq!(&bytes[..size], REPLY);
    Ok(())
}

#[tokio::test]
async fn a_datagram_that_the_system_refuses_counts_as_lost() -> Result<(), ControlError> {
    let mut network = Network::bind(&mut datagram_config()?).await?;
    let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(failure)?;
    // A socket needs a separate permission to send to the broadcast address.
    let refused = SocketAddr::from((Ipv4Addr::BROADCAST, 9));
    assert!(peer.send_to(REPLY, refused).await.is_err());
    deliver(&mut network, &peer, Datagram::new(refused, REPLY.to_vec())).await?;
    network.close().await
}

#[tokio::test]
async fn an_oversized_datagram_counts_as_lost() -> Result<(), ControlError> {
    let mut network = Network::bind(&mut datagram_config()?).await?;
    let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(failure)?;
    let address = peer.local_addr().map_err(failure)?;
    let oversized = Datagram::new(address, vec![b'a'; MAX_MESSAGE + 1]);
    deliver(&mut network, &peer, oversized).await?;
    network.close().await
}

#[tokio::test]
async fn an_oversized_message_leaves_its_connection_open() -> Result<(), ControlError> {
    let mut network = network().await?;
    let mut peer = TcpStream::connect(network.local_addr(0)?)
        .await
        .map_err(failure)?;
    peer.write_all(super::OPTIONS).await.map_err(failure)?;
    let Input::Packet(received) = network.next().await? else {
        return Err(ControlError::Capacity);
    };
    let oversized = Datagram::new(received.peer, vec![b'a'; MAX_MESSAGE + 1]);
    assert!(network.send_on(received.route, oversized).await?);
    let reply = Datagram::new(received.peer, REPLY.to_vec());
    assert!(network.send_on(received.route, reply).await?);
    let mut bytes = [0; REPLY.len()];
    Wait::Ready
        .bounded(peer.read_exact(&mut bytes))
        .await
        .map_err(failure)?
        .map_err(failure)?;
    assert_eq!(bytes, REPLY);
    network.close().await
}
