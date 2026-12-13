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
    let deadline = (u128::from(limit) + 1) * 1000;
    let active = u128::from(before) + u128::from(after);
    let mut clock = RecordingClock::new(limit);
    let first = clock.advance(before, gate(false, kani::any()));
    assert!(first == (limit != 0 && u128::from(before) >= deadline));
    let checkpoint = clock;
    assert!(clock.advance(kani::any(), gate(true, kani::any())) == first);
    assert!(clock == checkpoint);
    let expired = clock.advance(after, gate(false, kani::any()));
    assert!(expired == (limit != 0 && active >= deadline));
    if expired {
        let end = clock;
        assert!(clock.advance(kani::any(), gate(kani::any(), kani::any())));
        assert!(end == clock);
    }
    kani::cover!(limit == 0 && active > u128::from(u64::MAX) && !expired);
    kani::cover!(limit == u32::MAX && active + 1 == deadline && !expired);
    kani::cover!(!first && expired && active == deadline);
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

#[kani::proof]
#[kani::unwind(2)]
fn splitting_active_time_preserves_the_recording_clock() {
    use crate::RecordingClock;
    let limit: u32 = kani::any();
    let before: u64 = kani::any();
    let after: u64 = kani::any();
    let mut split = RecordingClock::new(limit);
    let mut combined = split;
    let first = split.advance(before, gate(false, kani::any()));
    let expired = split.advance(after, gate(false, kani::any()));
    assert!(combined.advance(before.saturating_add(after), RecordingGate::Open) == expired);
    assert!(combined == split);
    kani::cover!(limit > 0 && before.checked_add(after).is_none() && expired);
    kani::cover!(!first && expired && before != 0);
    kani::cover!(limit > 0 && before != 0 && after != 0 && !expired);
    kani::cover!(limit == 0 && before == u64::MAX && !expired);
}

#[kani::proof]
#[kani::unwind(2)]
fn paused_input_never_increases_the_recorded_trim() {
    use crate::RecordingTail;
    let seconds: u32 = kani::any();
    let saved: u64 = kani::any();
    let paused: u64 = kani::any();
    let mut tail = RecordingTail::new(seconds);
    let prior = tail.observe(saved, true, gate(false, kani::any()));
    let allowed = if seconds == 0 {
        0
    } else {
        (saved / 8).saturating_sub(200)
    };
    assert!(tail.trim_milliseconds() == allowed);
    let expired = tail.observe(paused, true, gate(true, kani::any()));
    assert!(tail.trim_milliseconds() == allowed);
    let end = tail;
    assert!(tail.observe(1, false, gate(kani::any(), kani::any())) == expired);
    assert!(
        tail == if expired {
            end
        } else {
            RecordingTail::new(seconds)
        }
    );
    kani::cover!(saved == 0 && expired);
    kani::cover!(allowed > 0 && !prior && expired);
    kani::cover!(prior && paused == u64::MAX);
    kani::cover!(seconds == 0 && !expired && saved > 1600);
    kani::cover!(allowed > 0 && !expired && paused > 0);
}

#[kani::proof]
#[kani::unwind(2)]
fn frame_boundaries_preserve_silent_samples_until_expiry() {
    use crate::RecordingTail;
    let seconds: u32 = kani::any();
    let left: u64 = kani::any();
    let right: u64 = kani::any();
    let mut split = RecordingTail::new(seconds);
    let mut whole = split;
    let prior = split.observe(left, true, gate(false, kani::any()));
    let checkpoint = split;
    let expired = split.observe(right, true, gate(false, kani::any()));
    let total = left.saturating_add(right);
    assert!(expired == whole.observe(total, true, RecordingGate::Open));
    if prior {
        assert!(split == checkpoint);
    } else {
        assert!(split.trim_milliseconds() == whole.trim_milliseconds());
        if left.checked_add(right).is_some() {
            assert!(split == whole);
        }
    }
    kani::cover!(left == 8007 && right == 1 && !prior && expired);
    kani::cover!(left.checked_add(right).is_none() && !prior && expired);
    kani::cover!(split.trim_milliseconds() > 0 && !expired);
    kani::cover!(prior && right > 0);
}

#[kani::proof]
#[kani::unwind(2)]
fn resume_starts_a_fresh_sample_interval_after_any_nonempty_pause() {
    use crate::RecordingTail;
    let seconds = kani::any::<u32>().max(1);
    let cutoff = (u64::from(seconds) * 1_000 + 1) * 8;
    let mut tail = RecordingTail::new(seconds);
    let before = kani::any::<u64>().min(cutoff - 2);
    let paused = kani::any::<u64>().clamp(1, cutoff - 1 - before);
    let resumed: u64 = kani::any();
    assert!(!tail.observe(before, true, gate(false, kani::any())));
    assert!(!tail.observe(paused, true, gate(true, kani::any())));
    let expired = tail.observe(resumed, true, gate(false, kani::any()));
    assert!(expired == (resumed >= cutoff));
    let span = if resumed == 0 { before } else { resumed };
    assert!(tail.trim_milliseconds() == (span / 8).saturating_sub(200));
    kani::cover!(seconds == 1 && paused == 1 && before == 7_992 && resumed == 8_007 && !expired);
    kani::cover!(paused == 7 && before == 8_000 && resumed == 8_008 && expired);
    kani::cover!(paused == 1 && resumed == 0 && tail.trim_milliseconds() > 0);
    kani::cover!(
        seconds == u32::MAX && before + paused == cutoff - 1 && resumed == u64::MAX && expired
    );
}

#[derive(Clone, Copy, PartialEq, Eq, kani::Arbitrary)]
enum StorageState {
    Pending,
    Active,
    Cancelling,
    Saving,
    Discarding,
}

#[derive(Clone, Copy, PartialEq, Eq, kani::Arbitrary)]
enum StorageEvent {
    Accept,
    Refuse,
    Save,
    Cancel,
    Release,
}

#[kani::proof]
#[kani::unwind(2)]
fn recording_results_follow_admission_and_the_first_stop() {
    use crate::{CallHandle, RecordingEnd, RecordingSession};
    use StorageEvent::{Accept, Cancel, Refuse, Release, Save};
    use StorageState::{Active, Cancelling, Discarding, Pending, Saving};

    let recipient = CallHandle::new(kani::any());
    let state: StorageState = kani::any();
    let event: StorageEvent = kani::any();
    let mut session = RecordingSession::new(recipient);
    let admitted = matches!(state, Active | Saving | Discarding);
    let cancelled = matches!(state, Cancelling | Discarding);
    let stopping = cancelled || state == Saving;
    if admitted {
        session.admit();
    }
    if cancelled {
        assert!(session.end(RecordingEnd::Cancel));
    } else if state == Saving {
        assert!(session.end(RecordingEnd::Finish));
    }
    assert!(session.pending() == (state == Pending));
    assert!(session.accepts_refusal() == !admitted);
    assert!(session.ending() == stopping);

    let refused = event == Refuse && session.accepts_refusal();
    match event {
        Accept => session.admit(),
        Refuse => assert!(refused == !admitted),
        Save => assert!(session.end(RecordingEnd::Finish) == (state == Active)),
        Cancel => assert!(session.end(RecordingEnd::Cancel) == !stopping),
        Release => session.release(),
    }
    let accepted = admitted || event == Accept;
    let discard = cancelled || (event == Cancel && !stopping);
    let save = state == Saving || (state == Active && matches!(event, Save | Release));
    if !refused {
        assert!(session.pending() == (!accepted && !discard));
        assert!(session.accepts_refusal() == !accepted);
        assert!(session.ending() == (save || discard));
    }
    let expected = (accepted && !discard).then_some(recipient);
    assert!(session.finish() == expected);

    kani::cover!(state == Pending && event == Accept);
    kani::cover!(state == Pending && event == Refuse);
    kani::cover!(state == Pending && event == Save);
    kani::cover!(state == Pending && event == Cancel);
    kani::cover!(state == Pending && event == Release);
    kani::cover!(state == Active && event == Accept);
    kani::cover!(state == Active && event == Refuse);
    kani::cover!(state == Active && event == Save);
    kani::cover!(state == Active && event == Cancel);
    kani::cover!(state == Active && event == Release);
    kani::cover!(state == Cancelling && event == Accept);
    kani::cover!(state == Cancelling && event == Refuse);
    kani::cover!(state == Cancelling && event == Save);
    kani::cover!(state == Cancelling && event == Cancel);
    kani::cover!(state == Cancelling && event == Release);
    kani::cover!(state == Saving && event == Accept);
    kani::cover!(state == Saving && event == Refuse);
    kani::cover!(state == Saving && event == Save);
    kani::cover!(state == Saving && event == Cancel);
    kani::cover!(state == Saving && event == Release);
    kani::cover!(state == Discarding && event == Accept);
    kani::cover!(state == Discarding && event == Refuse);
    kani::cover!(state == Discarding && event == Save);
    kani::cover!(state == Discarding && event == Cancel);
    kani::cover!(state == Discarding && event == Release);
}

#[kani::proof]
#[kani::unwind(2)]
fn only_nonempty_voice_resets_a_live_silence_interval() {
    use crate::RecordingTail;
    let seconds: u32 = kani::any();
    let before: u64 = kani::any();
    let voice: u64 = kani::any();
    let after: u64 = kani::any();
    let paused: bool = kani::any();
    let enabled = seconds != 0;
    let cutoff = (u64::from(seconds) * 1000 + 1) * 8;
    let mut tail = RecordingTail::new(seconds);
    let stopped = tail.observe(before, true, gate(false, kani::any()));
    assert!(stopped == (enabled && before >= cutoff));
    let saved = tail;
    assert!(tail.observe(voice, false, gate(paused, kani::any())) == stopped);
    let reset = voice != 0 && !stopped;
    assert!(
        tail == if reset {
            RecordingTail::new(seconds)
        } else {
            saved
        }
    );

    let expired = tail.observe(after, true, gate(false, kani::any()));
    let span = if !enabled {
        0
    } else if stopped {
        u128::from(before)
    } else if reset {
        u128::from(after)
    } else {
        u128::from(before) + u128::from(after)
    };
    assert!(expired == (span >= u128::from(cutoff)));
    let samples = span.min(u128::from(u64::MAX)) as u64;
    assert!(tail.trim_milliseconds() == (samples / 8).saturating_sub(200));
    if expired {
        let frozen = tail;
        assert!(tail.observe(kani::any(), kani::any(), gate(kani::any(), kani::any())));
        assert!(tail == frozen);
    }
    kani::cover!(seconds == 1 && before == 8007 && voice == 0 && after == 1 && expired);
    kani::cover!(seconds == 1 && before == 8007 && voice == 1 && after == 1 && !expired);
    kani::cover!(paused && reset && before > 1607 && after == 0);
    kani::cover!(!paused && reset && before > 1607 && after == cutoff);
    kani::cover!(stopped && voice > 0 && after == u64::MAX);
    kani::cover!(enabled && !stopped && voice == 0 && span > u128::from(u64::MAX));
    kani::cover!(!enabled && before == u64::MAX && voice == u64::MAX && after == u64::MAX);
    kani::cover!(seconds == u32::MAX && reset && after == cutoff - 1);
    kani::cover!(enabled && voice == 0 && before == 1600 && after == 7);
    kani::cover!(enabled && voice == 0 && before == 1607 && after == 1);
    kani::cover!(enabled && reset && before == cutoff - 1 && after == 1608);
}
