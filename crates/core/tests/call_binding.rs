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
