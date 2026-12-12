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
