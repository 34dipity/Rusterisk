use super::{answer, call, connect, desk, starts, Runner};
use crate::ControlError;
use rusterisk_api::calls::{CallEvent, CallSnapshot, CallState};
use rusterisk_core::Wake;
use tokio::sync::mpsc;

const OUTSIDE: &str = "0312345678";

fn office(route: &str) -> Result<Runner, ControlError> {
    let settings = super::super::number_tests::OFFICE.to_owned()
        + "[[routes]]\nfrom = [\"101\"]\ntrunk = \"gateway\"\napplication = \"reception\"\n"
        + route;
    let config =
        rusterisk_config::Config::from_toml(&settings).map_err(ControlError::Configuration)?;
    Ok(super::super::Controller::new(config, 16).1.compose())
}

fn offered(
    runner: &mut Runner,
    number: &str,
) -> Result<(mpsc::Receiver<CallEvent>, CallSnapshot), ControlError> {
    let mut events = connect(runner)?;
    runner.incoming_call(call("101", number)?, 0)??;
    assert!(starts(runner).is_empty());
    let Ok(CallEvent::Incoming { call }) = events.try_recv() else {
        return Err(ControlError::Invalid("Missing call to the line"));
    };
    Ok((events, call))
}

fn choose(
    runner: &mut Runner,
    call: &CallSnapshot,
    number: &str,
) -> Result<CallSnapshot, ControlError> {
    runner.app_call(
        &desk()?,
        call.id.clone(),
        super::super::CallCommand::Choose(number.into()),
        1,
    )
}

#[test]
fn an_app_lets_a_call_continue_to_the_number_the_phone_dialed() -> Result<(), ControlError> {
    for (route, dialed, sent) in [
        ("prefix = \"0\"", OUTSIDE, "0312345678@gateway"),
        (
            "number = \"902\"\nsend = \"5551201\"",
            "902",
            "5551201@gateway",
        ),
    ] {
        let mut runner = office(route)?;
        let (mut events, offer) = offered(&mut runner, dialed)?;
        assert_eq!(offer.from, "101");
        assert_eq!(offer.number, dialed);
        assert_eq!(offer.state, CallState::AwaitingDestination);
        assert_eq!(runner.wake()?, Wake::At(5_000));

        let ringing = choose(&mut runner, &offer, dialed)?;
        assert_eq!(ringing.state, CallState::Ringing);
        assert_eq!(ringing.destination.as_deref(), Some(dialed));
        assert_eq!(
            events.try_recv(),
            Ok(CallEvent::Updated {
                call: ringing.clone()
            })
        );
        let attempts = starts(&mut runner);
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].1, sent);
        assert_eq!(choose(&mut runner, &offer, dialed)?, ringing);
        assert!(starts(&mut runner).is_empty());

        answer(&mut runner, &attempts[0].0, 2)?;
        runner.end_app_call(&desk()?, offer.id, 3)?;
        assert_eq!(runner.control.call_slots().active, 0);
    }
    Ok(())
}

#[test]
fn an_app_cannot_send_a_call_to_an_outside_number_that_nobody_dialed() -> Result<(), ControlError> {
    let mut runner = office("prefix = \"0\"")?;
    let (_events, offer) = offered(&mut runner, OUTSIDE)?;
    for number in ["0312345679", "901", "5551200", "101", "gateway", ""] {
        assert_eq!(
            choose(&mut runner, &offer, number),
            Err(ControlError::Forbidden),
            "{number}"
        );
    }
    assert!(starts(&mut runner).is_empty());
    assert_eq!(runner.wake()?, Wake::At(5_000));
    assert_eq!(
        choose(&mut runner, &offer, "102")?.destination.as_deref(),
        Some("102")
    );
    assert_eq!(starts(&mut runner)[0].1, "102");
    assert!(matches!(
        choose(&mut runner, &offer, OUTSIDE),
        Err(ControlError::Conflict(_))
    ));
    Ok(())
}

#[test]
fn a_call_to_the_line_continues_without_its_app() -> Result<(), ControlError> {
    let sent = format!("{OUTSIDE}@gateway");
    let mut offline = office("prefix = \"0\"")?;
    offline.incoming_call(call("101", OUTSIDE)?, 0)??;
    assert_eq!(starts(&mut offline)[0].1, sent);

    let mut silent = office("prefix = \"0\"\ntimeout = 2")?;
    let (mut events, offer) = offered(&mut silent, OUTSIDE)?;
    silent.settle(1_999)?;
    assert!(starts(&mut silent).is_empty());
    silent.settle(2_000)?;
    assert_eq!(starts(&mut silent)[0].1, sent);
    assert!(matches!(
        events.try_recv(),
        Ok(CallEvent::Updated { call })
            if call.id == offer.id
                && call.state == CallState::Ringing
                && call.destination.as_deref() == Some(OUTSIDE)
    ));

    let mut closing = office("prefix = \"0\"")?;
    let (events, offer) = offered(&mut closing, OUTSIDE)?;
    drop(events);
    let routing = closing.app_call(&desk()?, offer.id, super::super::CallCommand::Get, 100)?;
    assert_eq!(routing.state, CallState::Routing);
    assert_eq!(routing.destination.as_deref(), Some(OUTSIDE));
    closing.settle(101)?;
    assert_eq!(starts(&mut closing)[0].1, sent);
    Ok(())
}
