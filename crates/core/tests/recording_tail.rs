use rusterisk_core::{RecordingGate, RecordingTail};

#[test]
fn a_pause_can_end_a_recording_without_counting_as_saved_silence() {
    let mut tail = RecordingTail::new(1);
    assert!(!tail.observe(800, false, RecordingGate::Open));
    assert!(!tail.observe(3200, true, RecordingGate::Open));
    assert_eq!(tail.trim_milliseconds(), 200);
    assert!(!tail.observe(4800, true, RecordingGate::Paused));
    assert!(tail.observe(8, true, RecordingGate::PausedSilent));
    assert_eq!(tail.trim_milliseconds(), 200);
    assert!(tail.observe(8000, false, RecordingGate::Open));
    assert_eq!(tail.trim_milliseconds(), 200);
}

#[test]
fn sample_boundaries_do_not_change_the_input_clock_or_the_saved_tail() {
    let mut tail = RecordingTail::new(1);
    assert!(!tail.observe(7, true, RecordingGate::Open));
    assert!(!tail.observe(3, false, RecordingGate::Open));
    assert!(!tail.observe(8001, true, RecordingGate::Silent));
    assert!(!tail.observe(6, true, RecordingGate::Open));
    assert_eq!(tail.trim_milliseconds(), 800);
    assert!(tail.observe(1, true, RecordingGate::Open));
    assert_eq!(tail.trim_milliseconds(), 801);
}

#[test]
fn an_empty_frame_or_a_disabled_limit_leaves_the_tail_unchanged() {
    let mut tail = RecordingTail::new(1);
    assert!(!tail.observe(8007, true, RecordingGate::Open));
    let current = tail;
    assert!(!tail.observe(0, false, RecordingGate::Paused));
    assert_eq!(tail, current);
    assert!(tail.observe(1, true, RecordingGate::Open));
    let mut disabled = RecordingTail::new(0);
    assert!(!disabled.observe(u64::MAX, true, RecordingGate::Open));
    assert_eq!(disabled, RecordingTail::new(0));
}

#[test]
fn any_paused_sample_separates_the_resumed_silence_from_the_previous_run() {
    for saved in 7_992..=7_999 {
        for paused in 1..=7 {
            let mut tail = RecordingTail::new(1);
            assert!(!tail.observe(saved, true, RecordingGate::Open));
            assert!(!tail.observe(paused, true, RecordingGate::PausedSilent));
            assert!(
                !tail.observe(8_007, true, RecordingGate::Open),
                "{saved} + {paused}"
            );
            assert_eq!(tail.trim_milliseconds(), 800);
            assert!(tail.observe(1, true, RecordingGate::Open));
            assert_eq!(tail.trim_milliseconds(), 801);
        }
    }
}
