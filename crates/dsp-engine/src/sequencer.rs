//! 8 patterns x 16 channels x 64 steps. Patterns init empty/active=false.
use protocol::{ChannelSource, StepData};

pub struct Sequencer {
    pub patterns: [[[StepData; 64]; 16]; 8],
    pub sources: [ChannelSource; 16],
    pub active_pattern: usize,
    pub length: usize, // 16/32/64 typical, clamped 1..64
    pub enabled: bool,
    pub selected_channel: usize,
    pub muted: [bool; 16],
    pub solo: [bool; 16],
}

impl Sequencer {
    pub fn new() -> Self {
        Self {
            patterns: std::array::from_fn(|_| {
                std::array::from_fn(|_| std::array::from_fn(|_| StepData::default()))
            }),
            sources: [ChannelSource::Synth; 16],
            active_pattern: 0,
            length: 16,
            enabled: false,
            selected_channel: 0,
            muted: [false; 16],
            solo: [false; 16],
        }
    }

    /// A channel plays when not muted and either no channel is soloed or it is.
    pub fn channel_audible(&self, ch: usize) -> bool {
        if self.muted[ch] {
            return false;
        }
        let any_solo = self.solo.iter().any(|&s| s);
        !any_solo || self.solo[ch]
    }
}

/// Cheap xorshift32 PRNG for step probability (fixed seed, no allocation).
pub struct Rng(pub u32);
impl Rng {
    pub fn next_f32(&mut self) -> f32 {
        let mut x = if self.0 == 0 { 0x9E3779B9 } else { self.0 };
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32) / 4294967296.0
    }
}
