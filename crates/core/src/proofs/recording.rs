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
