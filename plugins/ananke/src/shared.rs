//! What the audio thread shows the editor: the last stretch of the wet signal, the tempo, and
//! the notes the resonator is tuned to, all without locks.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::dsp::VOICES;

pub const RING: usize = 1 << 16;

pub struct Shared {
    wet: Vec<AtomicU32>,
    write: AtomicUsize,
    pub sample_rate: AtomicU32,
    tempo: AtomicU32,
    /// Up to six notes, a byte each, and their number in the top byte.
    notes: AtomicU64,
    /// Whether a key is held right now.
    pub keys_down: AtomicBool,
    /// Set by the editor's panic button; the audio thread silences everything and clears it.
    pub panic: AtomicBool,
    /// The gain the limiter is holding the wet signal at.
    limit: AtomicU32,
}

impl Default for Shared {
    fn default() -> Self {
        Self { wet: (0..RING).map(|_| AtomicU32::new(0)).collect(), write: AtomicUsize::new(0), sample_rate: AtomicU32::new(48000), tempo: AtomicU32::new(120f32.to_bits()), notes: AtomicU64::new(0), keys_down: AtomicBool::new(false), panic: AtomicBool::new(false), limit: AtomicU32::new(1f32.to_bits()) }
    }
}

impl Shared {
    /// Called from the audio thread with a stretch of the wet signal.
    pub fn push(&self, left: &[f32], right: &[f32]) {
        let mut w = self.write.load(Ordering::Relaxed);
        for (l, r) in left.iter().zip(right) {
            self.wet[w].store((0.5 * (l + r)).to_bits(), Ordering::Relaxed);
            w = (w + 1) & (RING - 1);
        }
        self.write.store(w, Ordering::Release);
    }

    /// How far the audio thread has written; changes whenever audio runs.
    pub fn position(&self) -> usize {
        self.write.load(Ordering::Acquire)
    }

    /// Copies the samples that end at `end` (a position as [`Shared::position`] gives it).
    pub fn read(&self, end: usize, out: &mut [f32]) {
        let start = end.wrapping_sub(out.len());
        for (i, v) in out.iter_mut().enumerate() {
            *v = f32::from_bits(self.wet[start.wrapping_add(i) & (RING - 1)].load(Ordering::Relaxed));
        }
    }

    pub fn set_limiting(&self, gain: f32) {
        self.limit.store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn limiting(&self) -> f32 {
        f32::from_bits(self.limit.load(Ordering::Relaxed))
    }

    pub fn set_tempo(&self, bpm: f32) {
        self.tempo.store(bpm.to_bits(), Ordering::Relaxed);
    }

    pub fn tempo(&self) -> f32 {
        f32::from_bits(self.tempo.load(Ordering::Relaxed))
    }

    pub fn set_notes(&self, notes: &[u8]) {
        let mut packed = (notes.len().min(VOICES) as u64) << 56;
        for (i, n) in notes.iter().take(VOICES).enumerate() {
            packed |= (*n as u64) << (8 * i);
        }
        self.notes.store(packed, Ordering::Relaxed);
    }

    pub fn notes(&self) -> ([u8; VOICES], usize) {
        let packed = self.notes.load(Ordering::Relaxed);
        (std::array::from_fn(|i| (packed >> (8 * i)) as u8), (packed >> 56) as usize)
    }
}
