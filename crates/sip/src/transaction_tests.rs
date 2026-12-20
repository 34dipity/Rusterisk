use super::{Receipt, Transactions};
use crate::{
    transfer::wire::{Dialog, Notification},
    DatagramOrigin, SignalingRoute, SipError,
};
use rsipstack::sip::{Request, Response, SipMessage};

const LIFETIME: u64 = 32_000;

fn route(port: u16) -> SignalingRoute {
    SignalingRoute::legacy(([127, 0, 0, 1], port).into())
}

fn request(method: &str, branch: &str, extra: &str) -> Result<Request, SipError> {
    let wire = format!("{method} sip:phone@127.0.0.1 SIP/2.0\r\nVia: SIP/2.0/UDP 127.0.0.1:5060;branch=z9hG4bK-{branch}\r\nFrom: <sip:server@127.0.0.1>;tag=server\r\nTo: <sip:phone@127.0.0.1>;tag=phone\r\nCall-ID: kept-requests\r\nCSeq: 2 {method}\r\nMax-Forwards: 70\r\n{extra}Content-Length: 0\r\n\r\n");
    match SipMessage::try_from(wire.as_str())? {
        SipMessage::Request(request) => Ok(request),
        SipMessage::Response(_) => Err(SipError::InvalidPacket),
    }
}

fn notify(subscription: u32) -> Result<Request, SipError> {
    request(
        "NOTIFY",
        &subscription.to_string(),
        &format!("Event: refer;id={subscription}\r\n"),
    )
}

fn notification(subscription: u32) -> Result<Notification, SipError> {
    Notification::from_request(&notify(subscription)?)?.ok_or(SipError::InvalidPacket)
}

fn response(sender: &str) -> Result<Response, SipError> {
    let wire = format!("SIP/2.0 200 OK\r\nVia: SIP/2.0/UDP 127.0.0.1:5060;branch=z9hG4bK-bye\r\nFrom: <sip:{sender}@127.0.0.1>;tag=server\r\nTo: <sip:phone@127.0.0.1>;tag=phone\r\nCall-ID: kept-requests\r\nCSeq: 2 BYE\r\nContent-Length: 0\r\n\r\n");
    match SipMessage::try_from(wire.as_str())? {
        SipMessage::Response(response) => Ok(response),
        SipMessage::Request(_) => Err(SipError::InvalidPacket),
    }
}

fn track(
    transactions: &mut Transactions,
    request: Request,
    port: u16,
    now: u64,
) -> Result<(), SipError> {
    transactions.track(
        request,
        route(port),
        b"sent",
        now,
        false,
        DatagramOrigin::Direct,
    )
}

fn subscriptions() -> Result<Transactions, SipError> {
    let mut transactions = Transactions::default();
    track(&mut transactions, notify(1)?, 5061, 0)?;
    track(&mut transactions, notify(2)?, 5061, 0)?;
    track(&mut transactions, notify(1)?, 5062, 0)?;
    track(&mut transactions, request("BYE", "bye", "")?, 5061, 0)?;
    Ok(transactions)
}

fn kept(transactions: &Transactions) -> Vec<(u16, Option<u32>)> {
    transactions
        .requests
        .values()
        .map(|pending| {
            let subscription = pending.notification.as_ref().map(|kept| kept.refer);
            (pending.route.peer.port(), subscription)
        })
        .collect()
}

#[test]
fn a_new_request_replaces_those_at_their_exact_expiry() -> Result<(), SipError> {
    for (now, remaining) in [(LIFETIME - 1, 2), (LIFETIME, 1)] {
        let mut transactions = Transactions::default();
        track(&mut transactions, request("BYE", "bye", "")?, 5061, 0)?;
        track(&mut transactions, request("BYE", "later", "")?, 5061, now)?;
        assert_eq!(transactions.len(), remaining, "{now}");
    }
    Ok(())
}

#[test]
fn a_changed_request_cannot_reuse_a_kept_transaction() -> Result<(), SipError> {
    let mut transactions = Transactions::default();
    let bye = request("BYE", "bye", "")?;
    track(&mut transactions, bye.clone(), 5061, 0)?;
    track(&mut transactions, bye, 5061, 1)?;
    let changed = request("BYE", "bye", "Reason: SIP;cause=200\r\n")?;
    assert!(matches!(
        track(&mut transactions, changed, 5061, 1),
        Err(SipError::InvalidPacket)
    ));
    assert_eq!(transactions.len(), 1);
    Ok(())
}

#[test]
fn a_reply_needs_the_same_sender_before_the_expiry() -> Result<(), SipError> {
    for (sender, now, consumed) in [
        ("server", LIFETIME - 1, true),
        ("server", LIFETIME, false),
        ("another", 1, false),
    ] {
        let mut transactions = Transactions::default();
        track(&mut transactions, request("BYE", "bye", "")?, 5061, 0)?;
        let receipt = transactions.receive(&response(sender)?, route(5061), now)?;
        assert_eq!(
            matches!(receipt, Receipt::Consumed),
            consumed,
            "{sender} {now}"
        );
        assert_eq!(transactions.len(), usize::from(!consumed));
    }
    Ok(())
}

#[test]
fn a_replaced_notification_leaves_other_subscriptions_and_routes() -> Result<(), SipError> {
    let mut transactions = subscriptions()?;
    transactions.cancel_notification(&notification(1)?, route(5061));
    let mut remaining = kept(&transactions);
    remaining.sort_unstable();
    assert_eq!(remaining, [(5061, None), (5061, Some(2)), (5062, Some(1))]);
    Ok(())
}

#[test]
fn an_ended_transfer_leaves_other_subscriptions_and_routes() -> Result<(), SipError> {
    let mut transactions = subscriptions()?;
    let dialog = Dialog::local(&notify(1)?)?;
    transactions.cancel_refer(&dialog, 1, route(5061));
    let mut remaining = kept(&transactions);
    remaining.sort_unstable();
    assert_eq!(remaining, [(5061, None), (5061, Some(2)), (5062, Some(1))]);
    Ok(())
}
