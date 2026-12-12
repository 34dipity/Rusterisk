use crate::{RecordingControl, RecordingGate};

fn gate(paused: bool, muted: bool) -> RecordingGate {
    match (paused, muted) {
        (false, false) => RecordingGate::Open,
        (false, true) => RecordingGate::Silent,
        (true, false) => RecordingGate::Paused,
        (true, true) => RecordingGate::PausedSilent,
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn pausing_and_muting_preserve_each_other() {
    let paused: bool = kani::any();
    let muted: bool = kani::any();
    let initial = gate(paused, muted);
    let stop: bool = kani::any();
    let silence: bool = kani::any();
    let pause = if stop {
        RecordingControl::Pause
    } else {
        RecordingControl::Resume
    };
    let mute = if silence {
        RecordingControl::Mute
    } else {
        RecordingControl::Unmute
    };
    let held = initial.apply(pause);
    let quiet = initial.apply(mute);
    assert!(held == gate(stop, muted));
    assert!(quiet == gate(paused, silence));
    assert!(held.apply(pause) == held);
    assert!(quiet.apply(mute) == quiet);
    assert!(held.apply(mute) == gate(stop, silence));
    assert!(quiet.apply(pause) == held.apply(mute));
    kani::cover!(paused && muted && !stop && !silence);
    kani::cover!(!paused && !muted && stop && silence);
    kani::cover!(stop && !silence);
    kani::cover!(!stop && silence);
}

#[kani::proof]
#[kani::unwind(2)]
fn only_active_time_counts_toward_the_recording_limit() {
    use crate::RecordingClock;
    let limit: u32 = kani::any();
    let before: u64 = kani::any();
    let after: u64 = kani::any();
    let last_allowed = u128::from(limit) * 1000 + 999;
    let active = u128::from(before) + u128::from(after);
    let mut clock = RecordingClock::new(limit);
    let first = clock.advance(before, gate(false, kani::any()));
    assert!(first == (limit != 0 && u128::from(before) > last_allowed));
    let checkpoint = clock;
    assert!(clock.advance(kani::any(), gate(true, kani::any())) == first);
    assert!(clock == checkpoint);
    let expired = clock.advance(after, gate(false, kani::any()));
    assert!(expired == (limit != 0 && active > last_allowed));
    let mut combined = RecordingClock::new(limit);
    assert!(combined.advance(before.saturating_add(after), RecordingGate::Open) == expired);
    assert!(combined == clock);
    if expired {
        assert!(clock.advance(kani::any(), gate(kani::any(), kani::any())));
        assert!(combined == clock);
    }
    kani::cover!(limit == 0 && active > u128::from(u64::MAX) && !expired);
    kani::cover!(limit == u32::MAX && active == last_allowed && !expired);
    kani::cover!(!first && expired && active == last_allowed + 1);
    kani::cover!(first && expired);
}

#[kani::proof]
#[kani::unwind(2)]
fn resumed_silence_starts_at_the_first_active_interval() {
    use crate::RecordingSilence;
    let seconds: u32 = kani::any();
    let paused: u64 = kani::any();
    let resumed: u64 = kani::any();
    let limit = u64::from(seconds) * 1000;
    let mut silence = RecordingSilence::new(seconds);
    let stopped = silence.observe(paused, true, gate(true, kani::any()));
    assert!(stopped == (limit != 0 && paused > limit));
    let saved = silence;
    assert!(silence.observe(0, true, gate(false, kani::any())) == stopped);
    assert!(silence == saved);
    let expired = silence.observe(resumed, true, gate(false, kani::any()));
    assert!(expired == (stopped || (limit != 0 && resumed > limit)));
    let expected = if limit == 0 {
        0
    } else if stopped || resumed == 0 {
        paused
    } else {
        resumed
    };
    assert!(silence.trailing_milliseconds() == expected);
    let end = silence;
    assert!(silence.observe(kani::any(), false, gate(kani::any(), kani::any())) == expired);
    assert!(
        silence
            == if expired {
                end
            } else {
                RecordingSilence::new(seconds)
            }
    );
    kani::cover!(stopped && resumed == 0);
    kani::cover!(!stopped && paused > 0 && expired && resumed == u64::MAX);
    kani::cover!(limit > 0 && paused == limit && resumed == limit && !expired);
    kani::cover!(limit == 0 && paused == u64::MAX && !expired);
}
