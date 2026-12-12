use crate::DtmfDigit;

#[kani::proof]
#[kani::unwind(2)]
fn dtmf_events_and_symbols_match_the_telephone_event_table() {
    // RFC 4733, Section 3.2, Table 3.
    let table = b"0123456789*#ABCD";
    let event: u8 = kani::any();
    let digit = DtmfDigit::from_event(event);
    let expected = table.get(usize::from(event)).copied().map(char::from);
    assert!(digit.map(DtmfDigit::symbol) == expected);
    if let Some(digit) = digit {
        assert!(digit.event() == event);
        assert!(DtmfDigit::from_symbol(digit.symbol()) == Some(digit));
    }
    let symbol: char = kani::any();
    let decoded = DtmfDigit::from_symbol(symbol);
    assert!(decoded.is_some() == matches!(symbol, '0'..='9' | '*' | '#' | 'A'..='D'));
    if let Some(digit) = decoded {
        assert!(digit.symbol() == symbol);
        assert!(DtmfDigit::from_event(digit.event()) == Some(digit));
    }
    kani::cover!(event < 10 && digit.is_some());
    kani::cover!(event == 10 && digit == Some(DtmfDigit::Star));
    kani::cover!(event == 11 && digit == Some(DtmfDigit::Hash));
    kani::cover!(event == 15 && digit == Some(DtmfDigit::D));
    kani::cover!(digit.is_none() && !symbol.is_ascii() && decoded.is_none());
}

#[kani::proof]
#[kani::unwind(10)]
fn every_requested_key_must_be_supported_before_admission() {
    use crate::{DtmfError, DtmfOutbox, DtmfTiming};
    let events: u16 = kani::any();
    let left = kani::any::<u8>() % 16;
    let right = kani::any::<u8>() % 16;
    let required = (1_u16 << left) | (1_u16 << right);
    let (Some(first), Some(second), Ok(timing)) = (
        DtmfDigit::from_event(left),
        DtmfDigit::from_event(right),
        DtmfTiming::new(0, 100, 100, 0),
    ) else {
        assert!(false, "valid telephone events and timing");
        return;
    };
    let ready = DtmfOutbox::new(events);
    assert!(ready.is_ok() == (events != 0));
    kani::cover!(events == 0 && ready.is_err());
    let Ok(mut outbox) = ready else { return };
    let command = outbox.admit(&[first, second], timing);
    assert!(command.is_ok() == (events & required == required));
    if let Err(error) = command {
        assert!(error == DtmfError::Unsupported);
        assert!(outbox.admit(&[first], timing).is_ok() == (events & (1_u16 << left) != 0));
    }
    kani::cover!(left == right && command.is_ok());
    kani::cover!(left != right && events == required && command.is_ok());
    kani::cover!(events == (1_u16 << left) && command.is_err());
    kani::cover!(events == (1_u16 << right) && command.is_err());
}
