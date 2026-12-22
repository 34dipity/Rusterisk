use super::support::{notifies, receipt, refer, status, Fixture};
use rsipstack::sip::{headers::untyped::ToTypedHeader, HeadersExt};
use rusterisk_sip::{Output, ReferKey, ReferProgress, SipError, SipEvent};

enum RefreshRejection {
    Response(u16),
    Packet,
}

fn closed(output: &Output, expected: ReferKey) -> bool {
    output.events.iter().any(
        |event| matches!(event, SipEvent::ReferSubscriptionEnded { refer } if *refer == expected),
    )
}

fn no_call_end(output: &Output) -> bool {
    !output.events.iter().any(|event| {
        matches!(
            event,
            SipEvent::Ended { .. } | SipEvent::IncomingEnded { .. }
        )
    })
}

#[test]
fn notify_rejection_checks_the_transaction_and_only_closes_its_subscription() -> Result<(), SipError>
{
    let mut fixture = Fixture::new(true, true)?;
    let first = refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let accepted = fixture
        .engine
        .refer_progress(first.key(), ReferProgress::Trying, 6)?;
    let first_notify = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
    let second =
        refer(fixture.receive("REFER", 4, "Refer-To: <sip:300@target.invalid>\r\n", 7)?)?;
    let accepted = fixture
        .engine
        .refer_progress(second.key(), ReferProgress::Trying, 8)?;
    let second_notify = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
    fixture
        .engine
        .receive(&receipt(&second_notify, 200)?, fixture.peer, 9)?;
    let wrong_peer = "127.0.0.1:5062".parse()?;
    let unmatched = fixture
        .engine
        .receive(&receipt(&first_notify, 481)?, wrong_peer, 10)?;
    assert!(!closed(&unmatched, first.key()));
    let mut wrong_tag = first_notify.clone();
    let changed = wrong_tag.to_header()?.typed()?.with_tag("unrelated".into());
    wrong_tag.to_header_mut()?.replace(changed.to_string());
    let unmatched = fixture
        .engine
        .receive(&receipt(&wrong_tag, 481)?, fixture.peer, 11)?;
    assert!(!closed(&unmatched, first.key()));
    let rejected = fixture
        .engine
        .receive(&receipt(&first_notify, 481)?, fixture.peer, 12)?;
    assert!(closed(&rejected, first.key()));
    assert!(!closed(&rejected, second.key()));
    assert!(no_call_end(&rejected));
    assert!(fixture
        .engine
        .refer_progress(first.key(), ReferProgress::Ringing, 2000)?
        .datagrams
        .is_empty());
    let ringing = fixture
        .engine
        .refer_progress(second.key(), ReferProgress::Ringing, 2000)?;
    assert_eq!(
        notifies(&ringing)?
            .first()
            .ok_or(SipError::InvalidPacket)?
            .body,
        b"SIP/2.0 180 Ringing\r\n"
    );
    let info = fixture.receive("INFO", 5, "", 2001)?;
    assert!(status(&info, 200));
    assert!(no_call_end(&info));
    Ok(())
}

#[test]
fn notify_timer_f_releases_the_subscription_without_ending_the_call() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let request =
        refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    fixture
        .engine
        .refer_progress(request.key(), ReferProgress::Trying, 6)?;
    let timed_out = fixture.engine.tick(32_006)?;
    assert!(closed(&timed_out, request.key()));
    assert!(no_call_end(&timed_out));
    assert!(timed_out.datagrams.is_empty());
    assert!(fixture
        .engine
        .refer_progress(request.key(), ReferProgress::Answered, 32_007)?
        .datagrams
        .is_empty());
    let info = fixture.receive("INFO", 4, "", 32_008)?;
    assert!(status(&info, 200));
    assert!(no_call_end(&info));
    Ok(())
}

#[test]
fn unsubscribe_only_terminates_the_matching_refer_usage() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let first = refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let accepted = fixture
        .engine
        .refer_progress(first.key(), ReferProgress::Trying, 6)?;
    let notification = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
    fixture
        .engine
        .receive(&receipt(&notification, 200)?, fixture.peer, 7)?;
    let second =
        refer(fixture.receive("REFER", 4, "Refer-To: <sip:300@target.invalid>\r\n", 8)?)?;
    let accepted = fixture
        .engine
        .refer_progress(second.key(), ReferProgress::Trying, 9)?;
    let notification = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
    fixture
        .engine
        .receive(&receipt(&notification, 200)?, fixture.peer, 10)?;
    let unsubscribed =
        fixture.receive("SUBSCRIBE", 5, "Event: refer;id=3\r\nExpires: 0\r\n", 11)?;
    assert!(status(&unsubscribed, 200));
    assert!(no_call_end(&unsubscribed));
    let notification = notifies(&unsubscribed)?
        .pop()
        .ok_or(SipError::InvalidPacket)?;
    assert_eq!(notification.body, b"SIP/2.0 100 Trying\r\n");
    assert!(notification.headers.iter().any(|header| header
        .name()
        .eq_ignore_ascii_case("Subscription-State")
        && header.value() == "terminated;reason=noresource"));
    let completed = fixture
        .engine
        .receive(&receipt(&notification, 200)?, fixture.peer, 12)?;
    assert!(closed(&completed, first.key()));
    assert!(!closed(&completed, second.key()));
    assert!(fixture
        .engine
        .refer_progress(first.key(), ReferProgress::Answered, 13)?
        .datagrams
        .is_empty());
    assert_eq!(
        notifies(
            &fixture
                .engine
                .refer_progress(second.key(), ReferProgress::Ringing, 1010)?
        )?
        .first()
        .ok_or(SipError::InvalidPacket)?
        .body,
        b"SIP/2.0 180 Ringing\r\n"
    );
    assert!(status(&fixture.receive("INFO", 6, "", 1011)?, 200));
    Ok(())
}

#[test]
fn subscription_refresh_outlives_bye_and_announces_the_current_status() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let request =
        refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let accepted = fixture
        .engine
        .refer_progress(request.key(), ReferProgress::Trying, 6)?;
    let notification = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
    fixture
        .engine
        .receive(&receipt(&notification, 200)?, fixture.peer, 7)?;
    assert!(status(&fixture.receive("BYE", 4, "", 8)?, 200));
    assert!(fixture.engine.tick(40_000)?.datagrams.is_empty());
    let refreshed = fixture.receive(
        "SUBSCRIBE",
        5,
        "Event: refer;id=3\r\nExpires: 120\r\n",
        40_001,
    )?;
    assert!(status(&refreshed, 200));
    let notification = notifies(&refreshed)?.pop().ok_or(SipError::InvalidPacket)?;
    assert_eq!(notification.body, b"SIP/2.0 100 Trying\r\n");
    assert!(notification.headers.iter().any(|header| header
        .name()
        .eq_ignore_ascii_case("Subscription-State")
        && header.value() == "active;expires=120"));
    fixture
        .engine
        .receive(&receipt(&notification, 200)?, fixture.peer, 40_002)?;
    assert!(fixture.engine.tick(160_000)?.datagrams.is_empty());
    let expired = fixture.engine.tick(160_001)?;
    assert_eq!(
        notifies(&expired)?
            .first()
            .ok_or(SipError::InvalidPacket)?
            .body,
        b"SIP/2.0 100 Trying\r\n"
    );
    assert!(no_call_end(&expired));
    Ok(())
}

#[test]
fn delayed_refer_replays_trying_until_a_final_reply_replaces_it() -> Result<(), SipError> {
    // RFC 4320 section 4.1 uses the point where Timer E reaches T2.
    let mut fixture = Fixture::new(true, true)?;
    let target = "Refer-To: <sip:200@target.invalid>\r\n";
    let request = refer(fixture.receive("REFER", 3, target, 5)?)?;
    let key = request.key();
    let identity = fixture
        .engine
        .refer_identity(key)
        .ok_or(SipError::InvalidPacket)?;
    assert!(!status(&fixture.engine.tick(3504)?, 100));
    assert!(fixture
        .receive("REFER", 3, target, 3504)?
        .datagrams
        .is_empty());
    let due = fixture.engine.tick(3505)?;
    assert!(status(&due, 100));
    let packet = due
        .datagrams
        .iter()
        .find(|packet| packet.bytes.starts_with(b"SIP/2.0 100 Trying\r\n"))
        .ok_or(SipError::InvalidPacket)?;
    assert!(identity.matches(packet)?);
    assert!(notifies(&due)?.is_empty());
    assert_eq!(fixture.engine.refer_reply_deadline(&identity)?, None);
    assert!(!status(&fixture.engine.tick(3506)?, 100));
    let retry = fixture.receive("REFER", 3, target, 3507)?;
    assert!(retry.events.is_empty());
    let [replayed] = retry.datagrams.as_slice() else {
        return Err(SipError::InvalidPacket);
    };
    assert_eq!(replayed.bytes, packet.bytes);
    assert!(identity.matches(replayed)?);
    let accepted = fixture
        .engine
        .refer_progress(key, ReferProgress::Trying, 3600)?;
    assert!(status(&accepted, 200));
    assert_eq!(notifies(&accepted)?.len(), 1);
    let replay = fixture.receive("REFER", 3, target, 3601)?;
    assert!(status(&replay, 200));
    assert!(!status(&replay, 100));
    assert!(notifies(&replay)?.is_empty());
    Ok(())
}

#[test]
fn suppressed_progress_sends_due_trying_once_before_the_timer_turn() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let target = "Refer-To: <sip:200@target.invalid>\r\nRefer-Sub: false\r\n";
    let key = refer(fixture.receive("REFER", 3, target, 5)?)?.key();
    for (now, due) in [(3504, false), (3505, true), (3506, false)] {
        let result = fixture
            .engine
            .refer_progress(key, ReferProgress::Trying, now)?;
        assert_eq!(status(&result, 100), due);
        assert!(notifies(&result)?.is_empty());
    }
    assert!(!status(&fixture.engine.tick(3507)?, 100));
    let retry = fixture.receive("REFER", 3, target, 3508)?;
    assert!(status(&retry, 100));
    let result = fixture
        .engine
        .refer_progress(key, ReferProgress::Ringing, 3509)?;
    assert!(status(&result, 200));
    assert!(!status(&result, 100));
    assert!(notifies(&result)?.is_empty());
    Ok(())
}

#[test]
fn late_trying_copies_the_origin_timestamp_and_replays_the_actual_delay() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let headers = "Refer-To: <sip:200@target.invalid>\r\ntImEsTaMp: 54.012\r\n";
    let key = refer(fixture.receive("REFER", 3, headers, 5)?)?.key();
    for now in [3578, 4005] {
        let reply = fixture.receive("REFER", 3, headers, now)?;
        assert!(status(&reply, 100));
        assert!(reply
            .datagrams
            .iter()
            .any(|packet| std::str::from_utf8(&packet.bytes)
                .is_ok_and(|text| text.contains("\r\nTimestamp: 54.012 3.573\r\n"))));
    }
    let final_reply = fixture
        .engine
        .refer_progress(key, ReferProgress::Trying, 4006)?;
    assert!(status(&final_reply, 200));
    for packet in &final_reply.datagrams {
        assert!(!std::str::from_utf8(&packet.bytes)?.contains("\r\nTimestamp:"));
    }
    Ok(())
}

#[test]
fn admission_times_out_before_timer_f_without_reviving_on_late_progress() -> Result<(), SipError> {
    let target = "Refer-To: <sip:200@target.invalid>\r\n";
    // Leave one T1 for the last reply before the default 32-second Timer F.
    for (now, expected) in [(31504, 200), (31505, 503), (32005, 503)] {
        for timer_first in [false, true] {
            let mut fixture = Fixture::new(true, true)?;
            let key = refer(fixture.receive("REFER", 3, target, 5)?)?.key();
            assert!(status(&fixture.engine.tick(3505)?, 100));
            if timer_first {
                let due = fixture.engine.tick(now)?;
                assert_eq!(status(&due, 503), expected == 503);
            }
            let result = fixture
                .engine
                .refer_progress(key, ReferProgress::Answered, now)?;
            if timer_first && expected == 503 {
                assert!(result.datagrams.is_empty());
            } else {
                assert!(status(&result, expected), "{now}");
            }
            if expected == 503 {
                assert!(notifies(&result)?.is_empty());
                assert!(fixture.engine.refer_identity(key).is_none());
            }
            let replay = fixture.receive("REFER", 3, target, now + 1)?;
            assert!(status(&replay, expected));
            assert!(replay.events.is_empty());
            assert!(notifies(&replay)?.is_empty());
        }
    }
    Ok(())
}

#[test]
fn a_rejected_notification_closes_the_later_of_two_transfers() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let mut transfers = Vec::new();
    for sequence in [3, 4] {
        let target = "Refer-To: <sip:200@target.invalid>\r\n";
        let request = refer(fixture.receive("REFER", sequence, target, 5)?)?;
        let progress = ReferProgress::Trying;
        let accepted = fixture.engine.refer_progress(request.key(), progress, 6)?;
        let notification = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
        transfers.push((request.key(), notification));
    }
    let [(first, _), (second, notification)] = transfers.as_slice() else {
        return Err(SipError::InvalidPacket);
    };
    let reply = receipt(notification, 481)?;
    let rejected = fixture.engine.receive(&reply, fixture.peer, 7)?;
    assert!(closed(&rejected, *second));
    assert!(!closed(&rejected, *first));
    Ok(())
}

#[test]
fn only_a_closed_peer_ends_its_undecided_transfer() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let pending =
        refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let unrelated = fixture.engine.disconnected("127.0.0.1:5062".parse()?);
    assert!(!closed(&unrelated, pending.key()));
    assert!(fixture.engine.refer_identity(pending.key()).is_some());
    let disconnected = fixture.engine.disconnected(fixture.peer);
    assert!(closed(&disconnected, pending.key()));
    assert!(fixture.engine.refer_identity(pending.key()).is_none());
    Ok(())
}

#[test]
fn pending_deadline_and_peer_close_have_explicit_cleanup() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let pending =
        refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let expired = fixture.engine.tick(32_005)?;
    assert!(status(&expired, 503));
    assert!(closed(&expired, pending.key()));
    assert!(no_call_end(&expired));
    assert!(fixture
        .engine
        .refer_progress(pending.key(), ReferProgress::Trying, 32_006)?
        .datagrams
        .is_empty());
    let active =
        refer(fixture.receive("REFER", 4, "Refer-To: <sip:200@target.invalid>\r\n", 32_007)?)?;
    fixture
        .engine
        .refer_progress(active.key(), ReferProgress::Trying, 32_008)?;
    let unrelated = fixture.engine.disconnected("127.0.0.1:5062".parse()?);
    assert!(!closed(&unrelated, active.key()));
    let disconnected = fixture.engine.disconnected(fixture.peer);
    assert!(closed(&disconnected, active.key()));
    assert!(fixture
        .engine
        .refer_progress(active.key(), ReferProgress::Answered, 32_009)?
        .datagrams
        .is_empty());
    assert!(fixture.engine.tick(650_000)?.datagrams.is_empty());
    Ok(())
}

#[test]
fn owner_capacity_rejects_before_allocation_and_keys_are_not_reused_after_release(
) -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let mut previous = Vec::new();
    for sequence in 3..67 {
        previous.push(
            refer(fixture.receive(
                "REFER",
                sequence,
                "Refer-To: <sip:200@target.invalid>\r\n",
                5,
            )?)?
            .key(),
        );
    }
    let full = fixture.receive("REFER", 67, "Refer-To: <sip:200@target.invalid>\r\n", 6)?;
    assert!(status(&full, 503));
    assert!(full.events.is_empty());
    let expired = fixture.engine.tick(32_005)?;
    assert_eq!(
        expired
            .events
            .iter()
            .filter(|event| matches!(event, SipEvent::ReferSubscriptionEnded { .. }))
            .count(),
        64
    );
    let admitted = refer(fixture.receive(
        "REFER",
        68,
        "Refer-To: <sip:200@target.invalid>\r\n",
        32_006,
    )?)?;
    assert!(!previous.contains(&admitted.key()));
    assert!(fixture
        .engine
        .refer_progress(previous[0], ReferProgress::Answered, 32_007)?
        .datagrams
        .is_empty());
    Ok(())
}

#[test]
fn notify_error_codes_preserve_other_dialog_usages_and_keep_non_terminating_errors_live(
) -> Result<(), SipError> {
    for (code, terminates) in [
        (404, true),
        (405, true),
        (410, true),
        (416, true),
        (480, true),
        (481, true),
        (482, true),
        (483, true),
        (484, true),
        (485, true),
        (489, true),
        (501, true),
        (604, true),
        (500, false),
        (503, false),
    ] {
        let mut fixture = Fixture::new(true, true)?;
        let request =
            refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
        let accepted = fixture
            .engine
            .refer_progress(request.key(), ReferProgress::Trying, 6)?;
        let notification = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
        let received = fixture
            .engine
            .receive(&receipt(&notification, code)?, fixture.peer, 7)?;
        assert_eq!(closed(&received, request.key()), terminates, "{code}");
        assert!(no_call_end(&received));
        let ringing = fixture
            .engine
            .refer_progress(request.key(), ReferProgress::Ringing, 2000)?;
        assert_eq!(
            notifies(&ringing)?.len(),
            usize::from(!terminates),
            "{code}"
        );
        assert!(status(&fixture.receive("INFO", 4, "", 2001)?, 200));
    }
    Ok(())
}

#[test]
fn subscribe_cannot_create_a_refer_usage_in_a_new_or_existing_dialog() -> Result<(), SipError> {
    // RFC 3515 section 2.4.4 reserves creation for REFER.
    for (recipient, expected) in [
        (Some("<sip:100@localhost>"), 403),
        (Some("<sip:100@localhost>;tag=unknown"), 481),
        (None, 403),
    ] {
        let mut fixture = Fixture::new(true, true)?;
        let packet = fixture.packet("SUBSCRIBE", 3, "Event: refer;id=99\r\nExpires: 120\r\n")?;
        let mut wire = std::str::from_utf8(&packet)?.to_owned();
        if let Some(recipient) = recipient {
            wire = wire.replace(fixture.answer.to_header()?.value(), recipient);
        }
        let rejected = fixture.engine.receive(wire.as_bytes(), fixture.peer, 5)?;
        assert!(status(&rejected, expected), "{recipient:?}");
        assert!(notifies(&rejected)?.is_empty());
        assert!(rejected.events.is_empty());
        let replay = fixture.engine.receive(wire.as_bytes(), fixture.peer, 6)?;
        assert!(status(&replay, expected));
        assert!(replay.events.is_empty());
        assert!(status(&fixture.receive("BYE", 4, "", 7)?, 200));
    }
    Ok(())
}

#[test]
fn event_names_accept_compact_headers_but_match_package_and_id_bytes() -> Result<(), SipError> {
    // RFC 6665 sections 8.2.1 and 8.4 distinguish the field name from its value.
    for (header, expected) in [
        ("Event: Refer;id=3\r\n", 489),
        ("Event: refer;id=003\r\n", 403),
        ("Event: refer;id=3\r\no: refer;id=3\r\n", 400),
        ("o: refer;id=3\r\n", 200),
        ("O: refer;ID=3;foo=bar\r\n", 200),
    ] {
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
        let reply = fixture.receive("SUBSCRIBE", 4, &format!("{header}Expires: 0\r\n"), 8)?;
        assert!(status(&reply, expected), "{header:?}");
        assert_eq!(notifies(&reply)?.len(), usize::from(expected == 200));
        let answered = fixture
            .engine
            .refer_progress(request.key(), ReferProgress::Answered, 9)?;
        assert_eq!(notifies(&answered)?.len(), usize::from(expected != 200));
        assert!(no_call_end(&reply));
    }
    Ok(())
}

fn short_subscription() -> Result<(Fixture, ReferKey), SipError> {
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
    let refreshed = fixture.receive("SUBSCRIBE", 4, "Event: refer;id=3\r\nExpires: 1\r\n", 8)?;
    assert!(status(&refreshed, 200));
    let notice = notifies(&refreshed)?.pop().ok_or(SipError::InvalidPacket)?;
    fixture
        .engine
        .receive(&receipt(&notice, 200)?, fixture.peer, 9)?;
    Ok((fixture, request.key()))
}

#[test]
fn refresh_must_arrive_before_expiry_even_without_a_timer_turn() -> Result<(), SipError> {
    // RFC 6665 section 4.2.1.4 ends the usage at its expiration time.
    for (now, expected) in [(1007, 200), (1008, 403), (1009, 403)] {
        let (mut fixture, key) = short_subscription()?;
        let reply = fixture.receive("SUBSCRIBE", 5, "Event: refer;id=3\r\nExpires: 5\r\n", now)?;
        assert!(status(&reply, expected), "{now}");
        assert_eq!(notifies(&reply)?.len(), usize::from(now < 1008));
        let elapsed = fixture.engine.tick(1010)?;
        assert_eq!(notifies(&elapsed)?.len(), usize::from(now >= 1008));
        assert!(no_call_end(&elapsed));
        let result = fixture
            .engine
            .refer_progress(key, ReferProgress::Answered, 1011)?;
        assert_eq!(notifies(&result)?.len(), usize::from(now < 1008));
    }
    Ok(())
}

#[test]
fn expiry_precedes_late_results_and_reports_only_known_progress() -> Result<(), SipError> {
    for last in [None, Some(ReferProgress::Ringing)] {
        for after in [
            None,
            Some(ReferProgress::Answered),
            Some(ReferProgress::Ringing),
        ] {
            let (mut fixture, key) = short_subscription()?;
            if let Some(progress) = last {
                let waiting = fixture.engine.refer_progress(key, progress, 10)?;
                assert!(waiting.datagrams.is_empty());
            }
            let closed = match after {
                Some(progress) => fixture.engine.refer_progress(key, progress, 1008)?,
                None => fixture.engine.tick(1008)?,
            };
            let notices = notifies(&closed)?;
            let [notice] = notices.as_slice() else {
                return Err(SipError::InvalidPacket);
            };
            let expected: &[u8] = if last.is_some() {
                b"SIP/2.0 180 Ringing\r\n"
            } else {
                b"SIP/2.0 100 Trying\r\n"
            };
            assert_eq!(notice.body, expected, "{last:?} then {after:?}");
            assert!(notice.headers.iter().any(|header| header
                .name()
                .eq_ignore_ascii_case("Subscription-State")
                && header.value() == "terminated;reason=noresource"));
            assert!(no_call_end(&closed));
            let repeated = fixture.engine.tick(1009)?;
            // The unanswered authentication challenge can still retry.
            assert!(repeated
                .datagrams
                .iter()
                .all(|packet| packet.bytes.starts_with(b"SIP/2.0 401 ")));
            assert!(no_call_end(&repeated));
            assert!(fixture
                .engine
                .refer_progress(key, ReferProgress::Answered, 1010)?
                .datagrams
                .is_empty());
        }
    }
    Ok(())
}

#[test]
fn due_ringing_survives_a_progress_turn_before_the_timer() -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let request =
        refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let key = request.key();
    let accepted = fixture
        .engine
        .refer_progress(key, ReferProgress::Trying, 6)?;
    let initial = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
    fixture
        .engine
        .receive(&receipt(&initial, 200)?, fixture.peer, 7)?;
    assert!(fixture
        .engine
        .refer_progress(key, ReferProgress::Ringing, 8)?
        .datagrams
        .is_empty());
    assert!(fixture
        .engine
        .refer_progress(key, ReferProgress::Ringing, 1005)?
        .datagrams
        .is_empty());
    let due = fixture
        .engine
        .refer_progress(key, ReferProgress::Trying, 1006)?;
    let notices = notifies(&due)?;
    assert_eq!(notices.len(), 1);
    let notice = notices.first().ok_or(SipError::InvalidPacket)?;
    assert_eq!(notice.body, b"SIP/2.0 180 Ringing\r\n");
    assert!(notice.headers.iter().any(|header| header
        .name()
        .eq_ignore_ascii_case("Subscription-State")
        && header.value() == "active;expires=599"));
    assert!(notifies(&fixture.engine.tick(1006)?)?.is_empty());
    Ok(())
}

#[test]
fn malformed_or_unmatched_refreshes_preserve_the_subscription() -> Result<(), SipError> {
    use RefreshRejection::{Packet, Response};
    let mut fixture = Fixture::new(true, true)?;
    let request =
        refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let accepted = fixture
        .engine
        .refer_progress(request.key(), ReferProgress::Trying, 6)?;
    let notification = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
    fixture
        .engine
        .receive(&receipt(&notification, 200)?, fixture.peer, 7)?;
    for (offset, (headers, expected)) in [
        ("Event: presence\r\nExpires: 0\r\n", Response(489)),
        ("Event: refer\r\nExpires: 0\r\n", Response(403)),
        ("Event: refer;id=003\r\nExpires: 0\r\n", Response(403)),
        ("Event: refer;id=3;id=3\r\nExpires: 0\r\n", Response(400)),
        ("Event: refer;id=3;\r\nExpires: 0\r\n", Response(400)),
        ("Event: refer;id=999\r\nExpires: 0\r\n", Response(403)),
        (
            "Event: refer;id=3\r\nEvent: refer;id=3\r\nExpires: 0\r\n",
            Response(400),
        ),
        ("Event: refer;id=3\r\nExpires: -1\r\n", Packet),
        ("Event: refer;id=3\r\nExpires: +1\r\n", Response(400)),
        ("Event: refer;id=3\r\nExpires: 4294967296\r\n", Packet),
        (
            "Event: refer;id=3\r\nExpires: 0\r\nExpires: 1\r\n",
            Response(400),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let sequence = u32::try_from(offset).map_err(|_| SipError::Capacity)? + 4;
        let packet = fixture.packet("SUBSCRIBE", sequence, headers)?;
        let parsed = rsipstack::sip::SipMessage::try_from(packet.as_slice());
        let received = fixture.receive("SUBSCRIBE", sequence, headers, u64::from(sequence) + 5);
        match expected {
            Response(code) => {
                assert!(parsed.is_ok(), "foreign parse for sequence {sequence}");
                let rejected = received?;
                assert!(status(&rejected, code), "{headers}");
                assert!(notifies(&rejected)?.is_empty());
                assert!(no_call_end(&rejected));
            }
            Packet => {
                assert!(parsed.is_err(), "foreign parse for sequence {sequence}");
                assert!(matches!(received, Err(SipError::Parse(_))));
            }
        }
    }
    let received = fixture.receive(
        "SUBSCRIBE",
        15,
        "Event: refer;id=3;extension=\"semi;colon\"\r\nExpires: 60\r\n",
        30,
    );
    assert!(
        received.is_ok(),
        "quoted extension: {:?}",
        received.as_ref().err()
    );
    let refreshed = received?;
    assert!(status(&refreshed, 200));
    assert_eq!(notifies(&refreshed)?.len(), 1);
    Ok(())
}

#[test]
fn a_subscription_target_refresh_updates_notify_routing_and_rejects_ambiguous_contacts(
) -> Result<(), SipError> {
    let mut fixture = Fixture::new(true, true)?;
    let request =
        refer(fixture.receive("REFER", 3, "Refer-To: <sip:200@target.invalid>\r\n", 5)?)?;
    let accepted = fixture
        .engine
        .refer_progress(request.key(), ReferProgress::Trying, 6)?;
    let notification = notifies(&accepted)?.pop().ok_or(SipError::InvalidPacket)?;
    fixture
        .engine
        .receive(&receipt(&notification, 200)?, fixture.peer, 7)?;
    let packet = fixture.packet("SUBSCRIBE", 4, "Event: refer;id=3\r\nExpires: 120\r\n")?;
    let packet = std::str::from_utf8(&packet)?.replace(
        "Contact: <sip:phone@127.0.0.1:5061>",
        "Contact: <sip:updated@127.0.0.1:5061;user=phone>",
    );
    let refreshed = fixture.engine.receive(packet.as_bytes(), fixture.peer, 8)?;
    assert!(status(&refreshed, 200));
    let notification = notifies(&refreshed)?.pop().ok_or(SipError::InvalidPacket)?;
    let updated = "sip:updated@127.0.0.1:5061;user=phone";
    assert_eq!(notification.uri.to_string(), updated);
    fixture
        .engine
        .receive(&receipt(&notification, 200)?, fixture.peer, 9)?;
    let ambiguous = fixture.receive(
        "SUBSCRIBE",
        5,
        "Event: refer;id=3\r\nExpires: 0\r\nContact: <sip:other@127.0.0.1:5061>\r\n",
        10,
    )?;
    assert!(status(&ambiguous, 400));
    assert!(notifies(&ambiguous)?.is_empty());
    for (index, (target, code)) in [
        ("sip:updated@127.0.0.1:5061;method=INVITE", Some(501)),
        ("sip:updated@127.0.0.1:5061?Subject=ignored", Some(501)),
        ("sip:updated:private-password@127.0.0.1:5061", Some(501)),
        ("sip:updated%0d%0a@127.0.0.1:5061", Some(400)),
        ("sip:updated@[::1]suffix", Some(400)),
        ("sip:updated@peer^invalid", None),
    ]
    .into_iter()
    .enumerate()
    {
        let sequence = u32::try_from(index).map_err(|_| SipError::Capacity)? + 6;
        let packet =
            fixture.packet("SUBSCRIBE", sequence, "Event: refer;id=3\r\nExpires: 0\r\n")?;
        let packet = std::str::from_utf8(&packet)?.replace(
            "Contact: <sip:phone@127.0.0.1:5061>",
            &format!("Contact: <{target}>"),
        );
        let rejected =
            fixture
                .engine
                .receive(packet.as_bytes(), fixture.peer, u64::from(sequence) + 5);
        let Some(code) = code else {
            assert!(matches!(rejected, Err(SipError::Parse(_))), "{target}");
            continue;
        };
        assert!(rejected.is_ok(), "expected a response for {target}");
        let rejected = rejected?;
        assert!(status(&rejected, code), "{target}");
        assert!(notifies(&rejected)?.is_empty());
        assert!(no_call_end(&rejected));
    }
    let ringing = fixture
        .engine
        .refer_progress(request.key(), ReferProgress::Ringing, 2000)?;
    assert_eq!(
        notifies(&ringing)?
            .first()
            .ok_or(SipError::InvalidPacket)?
            .uri
            .to_string(),
        updated
    );
    Ok(())
}
