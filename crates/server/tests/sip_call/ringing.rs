use super::{
    answer_dialog_at, failure, final_response, finish_bye, invite_at,
    transfer_peer::Peer,
    transfer_signals::acknowledge,
    wildcard_listener::{invitation, request, with_phones},
    wire::{reply, response},
};
use rsipstack::sip::{HeadersExt, Method};
use rusterisk_server::ControlError;
use std::net::{Ipv4Addr, SocketAddr};

async fn exercise([alice, bob]: [Peer; 2], server: SocketAddr) -> Result<(), ControlError> {
    invite_at(&alice.signal, server, alice.contact()?, alice.media()?).await?;
    let invite = invitation(&bob).await?;
    let to = invite.to_header().map_err(failure)?.value();
    let tagged = format!("{to};tag=phone");
    for (status, to) in [("100 Trying", to), ("180 Ringing", &tagged)] {
        let packet = reply(&invite, status, to, "", "")?;
        bob.signal
            .send_to(packet.as_bytes(), server)
            .await
            .map_err(failure)?;
    }
    while response(&alice.signal).await?.status_code.code() != 180 {}
    let (_media, _dialog, ack) =
        answer_dialog_at(&bob.signal, bob.contact()?, bob.media()?, Some("100")).await?;
    let answer = final_response(&alice.signal).await?;
    assert_eq!(answer.status_code.code(), 200);
    acknowledge(&bob.signal, &ack).await?;
    request(&alice, &answer, server, (2, Method::Ack)).await?;
    request(&alice, &answer, server, (3, Method::Bye)).await?;
    finish_bye(&bob.signal).await
}

#[tokio::test]
async fn a_caller_hears_ringing_from_a_phone_that_sent_trying_first() -> Result<(), ControlError> {
    with_phones(
        Ipv4Addr::UNSPECIFIED.into(),
        Ipv4Addr::LOCALHOST.into(),
        exercise,
    )
    .await
}
