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
