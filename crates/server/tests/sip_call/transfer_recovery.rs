use super::super::super::{
    failure, final_response, late_answer,
    loopback_extensions::{call, call_during},
    test_line,
    transfer_peer::Peer,
    update_direction, BranchNamespace,
};
use super::super::{account, contact};
use rsipstack::sip::{HeadersExt, Method, SipMessage};
use rusterisk_server::ControlError;
use std::net::{Ipv4Addr, SocketAddr};

#[tokio::test]
async fn a_busy_target_leaves_fresh_audio_in_both_directions() -> Result<(), ControlError> {
    check_recovery(Recovery::Busy).await
}

#[tokio::test]
async fn an_unanswered_target_leaves_fresh_audio_in_both_directions() -> Result<(), ControlError> {
    check_recovery(Recovery::Unanswered).await
}

#[tokio::test]
async fn cancelling_a_consultation_restores_fresh_audio_to_the_original_pair(
) -> Result<(), ControlError> {
    check_recovery(Recovery::CancelledConsultation).await
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recovery {
    Busy,
    Unanswered,
    CancelledConsultation,
}

async fn check_recovery(recovery: Recovery) -> Result<(), ControlError> {
    super::run(Recovery::settings, async |phones, config, target| {
        recovery.exercise(phones, config, target).await
    })
    .await
}

impl Recovery {
    pub(crate) fn settings(text: String) -> String {
        text.replace("[extensions.103]", "[extensions.103]\ntimeout = 2")
    }

    pub(crate) async fn exercise(
        self,
        phones: &super::Phones,
        config: &super::Config,
        target: SocketAddr,
    ) -> Result<(), ControlError> {
        let ip = Ipv4Addr::LOCALHOST.into();
        let third = Peer::bind(ip, ip).await?;
        let alice = account(config, "alice")?;
        let bob = account(config, "bob")?;
        let charlie = account(config, "charlie")?;
        for (phone, user) in [
            (&phones.alice, alice),
            (&phones.bob, bob),
            (&third, charlie),
        ] {
            contact(phone, user, target, 300).await?;
        }
        let desk = &phones.bob;
        call_during(
            target,
            &phones.alice,
            (&alice.username, alice.password.expose()),
            "102",
            desk,
            "bob",
            async |dialog| {
                update_direction(
                    &desk.signal,
                    target,
                    &dialog,
                    desk.media()?,
                    1,
                    2,
                    "sendonly",
                )
                .await?;
                match self {
                    Recovery::CancelledConsultation => {
                        let consultation = Peer::bind(ip, ip).await?;
                        call(target, &consultation, bob, "103", &third, "charlie").await?;
                    }
                    Recovery::Unanswered => {
                        let call_id = request_transfer(desk, target, &dialog).await?;
                        tokio::try_join!(
                            test_line::ring_until_cancelled(&third, "charlie"),
                            observe_failure(desk, target, &call_id, "408 Request Timeout")
                        )?;
                    }
                    Recovery::Busy => {
                        let call_id = request_transfer(desk, target, &dialog).await?;
                        tokio::try_join!(
                            test_line::decline(&third, "charlie"),
                            observe_failure(desk, target, &call_id, "486 Busy Here")
                        )?;
                    }
                }
                update_direction(
                    &desk.signal,
                    target,
                    &dialog,
                    desk.media()?,
                    3,
                    3,
                    "sendrecv",
                )
                .await
            },
        )
        .await?;
        call(target, desk, bob, "103", &third, "charlie").await?;
        for (phone, user) in [(&phones.alice, alice), (desk, bob), (&third, charlie)] {
            contact(phone, user, target, 0).await?;
        }
        Ok(())
    }
}

async fn request_transfer(
    desk: &Peer,
    target: SocketAddr,
    dialog: &str,
) -> Result<String, ControlError> {
    let SipMessage::Request(ack) = SipMessage::try_from(dialog).map_err(failure)? else {
        return Err(ControlError::Invalid("Missing desk dialog"));
    };
    let call_id = ack.call_id_header().map_err(failure)?.value();
    let from = ack.from_header().map_err(failure)?.value();
    let to = ack.to_header().map_err(failure)?.value();
    let local = desk.contact()?;
    let branch = BranchNamespace::random()?.branch(0);
    let remote = &ack.uri;
    let packet = format!("REFER {remote} SIP/2.0\r\nVia: SIP/2.0/UDP {local};branch={branch};rport\r\nFrom: {from}\r\nTo: {to}\r\nCall-ID: {call_id}\r\nCSeq: 2 REFER\r\nContact: <sip:bob@{local}>\r\nRefer-To: <sip:103@{target}>\r\nMax-Forwards: 70\r\nContent-Length: 0\r\n\r\n");
    desk.signal
        .send_to(packet.as_bytes(), target)
        .await
        .map_err(failure)?;
    let reply = final_response(&desk.signal).await?;
    assert_eq!(reply.status_code.code(), 202);
    assert_eq!(reply.call_id_header().map_err(failure)?.value(), call_id);
    Ok(call_id.to_string())
}

async fn observe_failure(
    desk: &Peer,
    target: SocketAddr,
    call_id: &str,
    status: &str,
) -> Result<(), ControlError> {
    let ringing = (status == "408 Request Timeout").then_some("180 Ringing");
    for expected in ["100 Trying"].into_iter().chain(ringing).chain([status]) {
        let (notice, remote) = late_answer::receive(&desk.signal, Method::Notify).await?;
        assert_eq!(remote, target);
        assert_eq!(notice.call_id_header().map_err(failure)?.value(), call_id);
        assert_eq!(notice.body, format!("SIP/2.0 {expected}\r\n").as_bytes());
        assert!(notice.headers.iter().any(
            |entry| entry.name().eq_ignore_ascii_case("Event") && entry.value() == "refer;id=2"
        ));
        assert!(notice.headers.iter().any(|entry| entry
            .name()
            .eq_ignore_ascii_case("Subscription-State")
            && entry.value().starts_with(if expected == status {
                "terminated;"
            } else {
                "active;"
            })));
        let reply = late_answer::reply(
            &notice,
            "200 OK",
            notice.to_header().map_err(failure)?.value(),
            "",
            "",
        )?;
        desk.signal
            .send_to(reply.as_bytes(), target)
            .await
            .map_err(failure)?;
    }
    Ok(())
}
