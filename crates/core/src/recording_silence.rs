use crate::RecordingGate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordingSilence(SilenceRun<1>);

impl RecordingSilence {
    pub const fn new(maximum_seconds: u32) -> Self {
        Self(SilenceRun::new(maximum_seconds))
    }

    pub fn observe(&mut self, milliseconds: u64, silent: bool, gate: RecordingGate) -> bool {
        self.0.observe(milliseconds, silent, gate)
    }

    pub const fn trailing_milliseconds(self) -> u64 {
        self.0.trailing_milliseconds()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SilenceRun<const UNITS_PER_MS: u64> {
    maximum_milliseconds: u64,
    phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Active {
        raw: u64,
        paused: u64,
        effective: u64,
    },
    Expired {
        trailing: u64,
    },
}

impl<const UNITS_PER_MS: u64> SilenceRun<UNITS_PER_MS> {
    const fn new(maximum_seconds: u32) -> Self {
        Self {
            maximum_milliseconds: maximum_seconds as u64 * 1000,
            phase: Phase::Active {
                raw: 0,
                paused: 0,
                effective: 0,
            },
        }
    }

    fn observe(&mut self, elapsed: u64, silent: bool, gate: RecordingGate) -> bool {
        match &mut self.phase {
            Phase::Expired { .. } => true,
            Phase::Active {
                raw,
                paused,
                effective,
            } => {
                if self.maximum_milliseconds == 0 || (silent && elapsed == 0) {
                    return false;
                }
                let active = raw.saturating_sub(*paused);
                *raw = if silent {
                    raw.saturating_add(elapsed)
                } else {
                    0
                };
                *effective = match gate {
                    RecordingGate::Paused | RecordingGate::PausedSilent => {
                        *paused = *raw;
                        *raw
                    }
                    RecordingGate::Open | RecordingGate::Silent => {
                        if silent {
                            active.saturating_add(elapsed)
                        } else {
                            *paused = 0;
                            0
                        }
                    }
                };
                if *effective / UNITS_PER_MS > self.maximum_milliseconds {
                    self.phase = Phase::Expired {
                        trailing: *effective,
                    };
                    true
                } else {
                    false
                }
            }
        }
    }

    const fn trailing_milliseconds(self) -> u64 {
        let units = match self.phase {
            Phase::Active { effective, .. } => effective,
            Phase::Expired { trailing } => trailing,
        };
        units / UNITS_PER_MS
    }
}

const SAMPLES_PER_MS: u64 = RecordingTail::RATE_HZ as u64 / 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordingTail {
    input: SilenceRun<SAMPLES_PER_MS>,
    saved_samples: u64,
}

impl RecordingTail {
    pub const RATE_HZ: u32 = 8000;

    pub const fn new(maximum_seconds: u32) -> Self {
        Self {
            input: SilenceRun::new(maximum_seconds),
            saved_samples: 0,
        }
    }

    pub fn observe(&mut self, samples: u64, silent: bool, gate: RecordingGate) -> bool {
        if matches!(self.input.phase, Phase::Expired { .. }) {
            return true;
        }
        if samples == 0 || self.input.maximum_milliseconds == 0 {
            return false;
        }
        if !silent {
            self.saved_samples = 0;
            return self.input.observe(0, false, gate);
        }
        if matches!(gate, RecordingGate::Open | RecordingGate::Silent) {
            self.saved_samples = self.saved_samples.saturating_add(samples);
        }
        self.input.observe(samples, true, gate)
    }

    pub fn trim_milliseconds(self) -> u64 {
        let saved = self.saved_samples / SAMPLES_PER_MS;
        self.input
            .trailing_milliseconds()
            .min(saved)
            .saturating_sub(200)
    }
}
