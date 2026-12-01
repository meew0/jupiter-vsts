//! What the audio thread shows the editor: the last stretch of the dry and the processed signal,
//! the notes in force and the notes held, all without locks.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::scales::NoteSet;

pub const RING: usize = 1 << 15;

pub struct Shared {
    dry: Vec<AtomicU32>,
    wet: Vec<AtomicU32>,
    write: AtomicUsize,
    pub sample_rate: AtomicU32,
    pub latency: AtomicU32,
    held: [AtomicU64; 2],
    /// The pitch classes sounds may land on right now, MIDI included.
    pub allowed: AtomicU32,
    /// The exact notes in force when MIDI names them one by one, else empty.
    exact: [AtomicU64; 2],
    exact_on: AtomicBool,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            dry: (0..RING).map(|_| AtomicU32::new(0)).collect(),
            wet: (0..RING).map(|_| AtomicU32::new(0)).collect(),
            write: AtomicUsize::new(0),
            sample_rate: AtomicU32::new(48000),
            latency: AtomicU32::new(0),
            held: [AtomicU64::new(0), AtomicU64::new(0)],
            allowed: AtomicU32::new(0xfff),
            exact: [AtomicU64::new(0), AtomicU64::new(0)],
            exact_on: AtomicBool::new(false),
        }
    }
}

impl Shared {
    /// Called from the audio thread with matching stretches of both signals.
    pub fn push(&self, dry: &[f32], wet: &[f32]) {
        let mut w = self.write.load(Ordering::Relaxed);
        for (d, v) in dry.iter().zip(wet) {
            self.dry[w].store(d.to_bits(), Ordering::Relaxed);
            self.wet[w].store(v.to_bits(), Ordering::Relaxed);
            w = (w + 1) & (RING - 1);
        }
        self.write.store(w, Ordering::Release);
    }

    /// How far the audio thread has written; changes whenever audio runs.
    pub fn position(&self) -> usize {
        self.write.load(Ordering::Acquire)
    }

    /// Copies the most recent samples of both signals.
    pub fn latest(&self, dry: &mut [f32], wet: &mut [f32]) {
        let n = dry.len();
        let start = self.position().wrapping_sub(n);
        for i in 0..n {
            let at = start.wrapping_add(i) & (RING - 1);
            dry[i] = f32::from_bits(self.dry[at].load(Ordering::Relaxed));
            wet[i] = f32::from_bits(self.wet[at].load(Ordering::Relaxed));
        }
    }

    pub fn set_notes(&self, held: NoteSet, exact: Option<NoteSet>) {
        self.exact_on.store(exact.is_some(), Ordering::Relaxed);
        let exact = exact.unwrap_or_default();
        for i in 0..2 {
            self.held[i].store(held.0[i], Ordering::Relaxed);
            self.exact[i].store(exact.0[i], Ordering::Relaxed);
        }
    }

    pub fn held(&self) -> NoteSet {
        NoteSet([self.held[0].load(Ordering::Relaxed), self.held[1].load(Ordering::Relaxed)])
    }

    /// The exact landing notes, if the map goes by exact notes right now.
    pub fn exact(&self) -> Option<NoteSet> {
        self.exact_on.load(Ordering::Relaxed).then(|| NoteSet([self.exact[0].load(Ordering::Relaxed), self.exact[1].load(Ordering::Relaxed)]))
    }
}
