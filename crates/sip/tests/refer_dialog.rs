use rsipstack::sip::{headers::untyped::ToTypedHeader, HeadersExt, Method};
use rusterisk_sip::{ReferFailure, ReferProgress, SipError, SipEvent};
#[path = "refer_dialog/attended_request.rs"]
mod attended_request;
#[path = "refer_dialog/cleanup.rs"]
mod cleanup;
#[path = "refer_dialog/delivery.rs"]
mod delivery;
pub mod profiles;
#[path = "refer_dialog/replacement.rs"]
mod replacement;
#[path = "refer_dialog/support.rs"]
mod support;
#[path = "support/twins.rs"]
mod twins;
#[path = "refer_dialog/wake_twins.rs"]
mod wake_twins;
use support::{notifies, receipt, refer, status, Fixture};

#[test]
fn refer_waits_for_application_acceptance_and_keeps_authenticated_authority() -> Result<(), SipError>
{
    let mut fixture = Fixture::new(true, true)?;
    let requested = fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?;
    assert!(requested.datagrams.is_empty());
    let request = refer(requested)?;
    assert_eq!(request.target().extension(), "200");
    assert_eq!(request.authority().endpoint(), "alice");
    assert_eq!(request.authority().context(), "internal");
    assert_eq!(request.authority().authenticated_identity(), Some("phone"));
    let replay = fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 6)?;
    assert!(replay.events.is_empty());
    assert!(replay.datagrams.is_empty());
    let accepted = fixture
        // RFC 7647 section 5 replaces the response required by RFC 3515.
        .engine
        .refer_progress(request.key(), ReferProgress::Trying, 7)?;
    assert!(status(&accepted, 200));
    let notifications = notifies(&accepted)?;
    assert_eq!(notifications.len(), 1);
    let notification = &notifications[0];
    assert_eq!(notification.body, b"SIP/2.0 100 Trying\r\n");
    assert_eq!(
        notification.from_header()?.value(),
        fixture.answer.to_header()?.value()
    );
    assert_eq!(
        notification.to_header()?.value(),
        fixture.answer.from_header()?.value()
    );
    assert_eq!(
        notification.call_id_header()?.value(),
        fixture.answer.call_id_header()?.value()
    );
    assert_eq!(
        notification
            .headers
            .iter()
            .filter(|header| header.name().eq_ignore_ascii_case("Event"))
            .map(|header| header.value())
            .collect::<Vec<_>>(),
        ["refer;id=3"]
    );
    assert!(notification.headers.iter().any(|header| header
        .name()
        .eq_ignore_ascii_case("Subscription-State")
        && header.value() == "active;expires=600"));
    assert!(notification
        .headers
        .iter()
        .any(|header| header.name().eq_ignore_ascii_case("Content-Type")
            && header.value().split(';').next() == Some("message/sipfrag")));
    assert_eq!(
        notification
            .headers
            .iter()
            .find(|header| header.name().eq_ignore_ascii_case("Content-Length"))
            .ok_or(SipError::InvalidPacket)?
            .value()
            .parse::<usize>()
            .map_err(|_| SipError::InvalidPacket)?,
        notification.body.len()
    );
    let replay = fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 8)?;
    assert!(status(&replay, 200));
    assert!(replay.events.is_empty());
    assert!(notifies(&replay)?.is_empty());
    Ok(())
}

#[test]
fn notify_uses_the_dialog_sequence_and_outlives_the_invite_usage() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let request =
        refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let accepted = fixture
        .engine
        .refer_progress(request.key(), ReferProgress::Trying, 6)?;
    let initial = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
    fixture
        .engine
        .receive(&receipt(&initial, 200)?, fixture.peer, 7)?;
    let digit = rusterisk_core::DtmfDigit::from_event(1).ok_or(SipError::InvalidPacket)?;
    let info = fixture.engine.send_info(&fixture.id, 7, digit, 100, 8)?;
    let info = support::request(&info.datagrams.first().ok_or(SipError::InvalidPacket)?.bytes)?;
    assert!(info.cseq_header()?.typed()?.seq > initial.cseq_header()?.typed()?.seq);
    fixture
        .engine
        .receive(&receipt(&info, 200)?, fixture.peer, 9)?;
    let ended = fixture.engine.cancel(&fixture.id, 7, 10)?;
    let bye = support::request(
        &ended
            .datagrams
            .first()
            .ok_or(SipError::InvalidPacket)?
            .bytes,
    )?;
    assert_eq!(bye.method, Method::Bye);
    assert!(bye.cseq_header()?.typed()?.seq > info.cseq_header()?.typed()?.seq);
    fixture
        .engine
        .receive(&receipt(&bye, 200)?, fixture.peer, 11)?;
    assert!(fixture.engine.tick(40_000)?.datagrams.is_empty());
    let completed =
        fixture
            .engine
            .refer_progress(request.key(), ReferProgress::Answered, 40_001)?;
    let final_notify = notifies(&completed)?.pop().ok_or(SipError::InvalidPacket)?;
    assert_eq!(final_notify.body, b"SIP/2.0 200 OK\r\n");
    assert!(final_notify.cseq_header()?.typed()?.seq > bye.cseq_header()?.typed()?.seq);
    assert!(final_notify.headers.iter().any(|header| header
        .name()
        .eq_ignore_ascii_case("Subscription-State")
        && header.value() == "terminated;reason=noresource"));
    fixture
        .engine
        .receive(&receipt(&final_notify, 200)?, fixture.peer, 40_002)?;
    let repeated = fixture
        .engine
        .refer_progress(request.key(), ReferProgress::Trying, 40_003)?;
    assert!(repeated.datagrams.is_empty());
    assert!(repeated.events.is_empty());
    assert!(fixture.engine.tick(650_000)?.datagrams.is_empty());
    Ok(())
}

#[test]
fn configured_transfer_denial_and_application_rejection_do_not_accept_a_subscription(
) -> Result<(), SipError> {
    let mut denied = Fixture::new(false, true)?;
    let rejected = denied.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?;
    assert!(status(&rejected, 603));
    assert!(rejected.events.is_empty());
    assert!(notifies(&rejected)?.is_empty());
    assert!(status(&denied.receive("BYE", 4, "", 6)?, 200));
    let mut fixture = Fixture::new(true, true)?;
    let request =
        refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let rejected = fixture.engine.refer_progress(
        request.key(),
        ReferProgress::Rejected(ReferFailure::Unsupported),
        6,
    )?;
    assert!(status(&rejected, 501));
    assert!(notifies(&rejected)?.is_empty());
    let repeated = fixture
        .engine
        .refer_progress(request.key(), ReferProgress::Trying, 7)?;
    assert!(repeated.datagrams.is_empty());
    assert!(status(&fixture.receive("BYE", 4, "", 8)?, 200));
    Ok(())
}

#[test]
fn a_target_timeout_is_never_a_408_reply_to_refer() -> Result<(), SipError> {
    // RFC 4320 section 4.2 applies to the REFER response.
    let target = "Refer-To: <sip:200@target.invalid>\r\n";
    for (progress, extra, code) in [
        (ReferProgress::Rejected(ReferFailure::Timeout), "", 504),
        (
            ReferProgress::Failed(ReferFailure::Timeout),
            "Refer-Sub: false\r\n",
            504,
        ),
        (ReferProgress::Failed(ReferFailure::Timeout), "", 200),
    ] {
        let mut fixture = Fixture::new(true, true)?;
        let headers = format!("{target}{extra}");
        let request = refer(fixture.receive("REFER", 3, &headers, 5)?)?;
        let output = fixture.engine.refer_progress(request.key(), progress, 6)?;
        assert!(!status(&output, 408));
        assert!(status(&output, code));
        let notices = notifies(&output)?;
        if code == 200 {
            let [initial, result] = notices.as_slice() else {
                return Err(SipError::InvalidPacket);
            };
            assert_eq!(initial.body, b"SIP/2.0 100 Trying\r\n");
            assert_eq!(result.body, b"SIP/2.0 408 Request Timeout\r\n");
        } else {
            assert!(notices.is_empty());
        }
        let cached = fixture.receive("REFER", 3, &headers, 7)?;
        assert!(status(&cached, code));
        assert!(notifies(&cached)?.is_empty());
    }
    Ok(())
}

#[test]
fn each_transfer_failure_reports_its_own_code_in_the_notification() -> Result<(), SipError> {
    for (failure, code) in [
        (ReferFailure::NotFound, 404),
        (ReferFailure::Forbidden, 403),
        (ReferFailure::Unsupported, 501),
        (ReferFailure::Unavailable, 503),
        (ReferFailure::Busy, 486),
        (ReferFailure::Timeout, 408),
        (ReferFailure::Cancelled, 487),
        (ReferFailure::Declined, 603),
        (ReferFailure::Internal, 500),
    ] {
        assert_eq!(failure.code(), code);
        let mut fixture = Fixture::new(true, true)?;
        let target = "Refer-To: <sip:200@target.invalid>\r\n";
        let request = refer(fixture.receive("REFER", 3, target, 5)?)?;
        let progress = ReferProgress::Failed(failure);
        let output = fixture.engine.refer_progress(request.key(), progress, 6)?;
        let result = notifies(&output)?.pop().ok_or(SipError::InvalidPacket)?;
        assert!(result
            .body
            .starts_with(format!("SIP/2.0 {code} ").as_bytes()));
    }
    Ok(())
}

#[test]
fn only_successful_suppression_advertises_a_contact_and_no_subscription() -> Result<(), SipError> {
    // RFC 3515 section 2.2 and RFC 4488 section 4 govern successful replies.
    for (progress, code) in [
        (ReferProgress::HandedOff, 200),
        (ReferProgress::Ringing, 200),
        (ReferProgress::Answered, 200),
        (ReferProgress::Failed(ReferFailure::Busy), 486),
        (ReferProgress::Rejected(ReferFailure::Forbidden), 403),
    ] {
        let mut fixture = Fixture::new(true, true)?;
        let headers = "Refer-To: <sip:200@target.invalid>\r\nRefer-Sub: false\r\n";
        let request = refer(fixture.receive("REFER", 3, headers, 5)?)?;
        let reply = fixture.engine.refer_progress(request.key(), progress, 6)?;
        assert!(status(&reply, code));
        let [packet] = reply.datagrams.as_slice() else {
            return Err(SipError::InvalidPacket);
        };
        let wire = std::str::from_utf8(&packet.bytes)?;
        if code == 200 {
            let contact = fixture.answer.contact_header()?.value();
            assert!(
                wire.contains(&format!("\r\nContact: {contact}\r\n")),
                "{progress:?}"
            );
            assert!(wire.contains("\r\nRefer-Sub: false\r\n"));
        } else {
            assert!(!wire.contains("\r\nRefer-Sub:"), "{progress:?}");
        }
        let replay = fixture.receive("REFER", 3, headers, 7)?;
        assert_eq!(
            replay
                .datagrams
                .first()
                .ok_or(SipError::InvalidPacket)?
                .bytes,
            packet.bytes
        );
        assert!(notifies(&replay)?.is_empty());
    }
    Ok(())
}

#[test]
fn wire_suppression_and_handoff_completion_do_not_claim_a_target_answer() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let request = refer(fixture.receive(
        "REFER",
        3,
        "Refer-To: <sip:200@target.invalid>\r\nRefer-Sub: false\r\n",
        5,
    )?)?;
    let pending = fixture
        .engine
        .refer_progress(request.key(), ReferProgress::Trying, 6)?;
    assert!(pending.datagrams.is_empty());
    let accepted = fixture
        .engine
        .refer_progress(request.key(), ReferProgress::HandedOff, 7)?;
    assert!(status(&accepted, 200));
    assert!(notifies(&accepted)?.is_empty());
    assert!(accepted.datagrams.iter().any(|packet| packet
        .bytes
        .windows(b"Refer-Sub: false".len())
        .any(|value| value == b"Refer-Sub: false")));
    assert!(!accepted
        .events
        .iter()
        .any(|event| matches!(event, SipEvent::Answered { .. })));
    let mut immediate = Fixture::new(true, false)?;
    let request =
        refer(immediate.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let accepted = immediate
        .engine
        .refer_progress(request.key(), ReferProgress::Trying, 6)?;
    assert!(status(&accepted, 200));
    let completed = immediate
        .engine
        .refer_progress(request.key(), ReferProgress::HandedOff, 7)?;
    assert_eq!(
        notifies(&completed)?
            .first()
            .ok_or(SipError::InvalidPacket)?
            .body,
        b"SIP/2.0 200 OK\r\n"
    );
    assert!(!completed
        .events
        .iter()
        .any(|event| matches!(event, SipEvent::Answered { .. })));
    Ok(())
}
