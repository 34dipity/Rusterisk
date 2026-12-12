use crate::RecordingGate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordingSilence {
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

impl RecordingSilence {
    pub const fn new(maximum_seconds: u32) -> Self {
        Self {
            maximum_milliseconds: maximum_seconds as u64 * 1000,
            phase: Phase::Active {
                raw: 0,
                paused: 0,
                effective: 0,
            },
        }
    }

    pub fn observe(&mut self, milliseconds: u64, silent: bool, gate: RecordingGate) -> bool {
        match &mut self.phase {
            Phase::Expired { .. } => true,
            Phase::Active {
                raw,
                paused,
                effective,
            } => {
                if self.maximum_milliseconds == 0 || (silent && milliseconds == 0) {
                    return false;
                }
                let active = raw.saturating_sub(*paused);
                *raw = if silent {
                    raw.saturating_add(milliseconds)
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
                            active.saturating_add(milliseconds)
                        } else {
                            *paused = 0;
                            0
                        }
                    }
                };
                if *effective > self.maximum_milliseconds {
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

    pub const fn trailing_milliseconds(self) -> u64 {
        match self.phase {
            Phase::Active { effective, .. } => effective,
            Phase::Expired { trailing } => trailing,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordingTail {
    input: RecordingSilence,
    partial_samples: u64,
    saved_samples: u64,
}

impl RecordingTail {
    pub const RATE_HZ: u32 = 8000;
    const SAMPLES_PER_MS: u64 = Self::RATE_HZ as u64 / 1000;

    pub const fn new(maximum_seconds: u32) -> Self {
        Self {
            input: RecordingSilence::new(maximum_seconds),
            partial_samples: 0,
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
            self.partial_samples = 0;
            self.saved_samples = 0;
            return self.input.observe(0, false, gate);
        }
        if matches!(gate, RecordingGate::Open | RecordingGate::Silent) {
            self.saved_samples = self.saved_samples.saturating_add(samples);
        }
        let partial = samples % Self::SAMPLES_PER_MS + self.partial_samples;
        self.partial_samples = partial % Self::SAMPLES_PER_MS;
        let milliseconds = samples / Self::SAMPLES_PER_MS + partial / Self::SAMPLES_PER_MS;
        self.input.observe(milliseconds, true, gate)
    }

    pub fn trim_milliseconds(self) -> u64 {
        let saved = self.saved_samples / Self::SAMPLES_PER_MS;
        self.input
            .trailing_milliseconds()
            .min(saved)
            .saturating_sub(200)
    }
}
