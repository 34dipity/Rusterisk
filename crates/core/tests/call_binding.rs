use rusterisk_core::{CallBinding, CallHandle};

#[test]
fn media_requires_the_starting_phone_and_current_settings() {
    let initial = CallHandle::new(41);
    for (start, phone, current, expected) in [
        (false, false, false, false),
        (true, false, false, false),
        (false, true, false, false),
        (true, true, false, false),
        (false, false, true, false),
        (true, false, true, false),
        (false, true, true, false),
        (true, true, true, true),
    ] {
        let call = CallBinding::new(initial, ("desk", initial), start);
        assert_eq!(call.initial(), initial);
        assert_eq!(call.current(), &("desk", initial));
        assert_eq!(call.media_permitted(phone, current), expected);
    }
}

#[test]
fn two_handoffs_and_a_rollback_keep_the_original_call_and_media_setting() {
    let initial = CallHandle::new(41);
    let first = ("desk", initial);
    let second = ("hall", CallHandle::new(46));
    let third = ("desk", CallHandle::new(105));
    for start in [false, true] {
        let mut call = CallBinding::new(initial, first, start);
        for (previous, replacement) in [(first, second), (second, third), (third, second)] {
            call.handoff(&previous, &replacement);
            assert_eq!(call.initial(), initial);
            assert_eq!(call.current(), &replacement);
            assert_eq!(call.media_permitted(true, true), start);
        }
    }
}
