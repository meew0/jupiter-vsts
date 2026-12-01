//! Shapes the processed signal by the dry one, bin by bin: `morph` gives it the dry signal's
//! magnitudes back while keeping its own phases (so its colour stays but attacks and tails follow
//! the source), and the gate silences bins in which the dry signal is quiet (so rings stop when
//! the source does).

use std::f32::consts::TAU;
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

pub struct Sculpt {
    n: usize,
    hop: usize,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    wet_in: [Vec<f32>; 2],
    dry_in: [Vec<f32>; 2],
    output: [Vec<f32>; 2],
    pos: usize,
    count: usize,
    time: Vec<f32>,
    wet: Vec<Complex32>,
    dry: Vec<Complex32>,
    scratch: Vec<Complex32>,
    open: [Vec<f32>; 2],
}

impl Sculpt {
    pub fn new(sr: f32) -> Self {
        let n = 1024 * if sr > 100_000.0 { 4 } else if sr > 50_000.0 { 2 } else { 1 };
        let mut planner = RealFftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(n);
        let inv = planner.plan_fft_inverse(n);
        let scratch = vec![Complex32::default(); fwd.get_scratch_len().max(inv.get_scratch_len())];
        let buf = || vec![0.0; n];
        Self {
            n,
            hop: n / 4,
            fwd,
            inv,
            window: (0..n).map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos()).collect(),
            wet_in: [buf(), buf()],
            dry_in: [buf(), buf()],
            output: [buf(), buf()],
            pos: 0,
            count: 0,
            time: buf(),
            wet: vec![Complex32::default(); n / 2 + 1],
            dry: vec![Complex32::default(); n / 2 + 1],
            scratch,
            open: [vec![1.0; n / 2 + 1], vec![1.0; n / 2 + 1]],
        }
    }

    pub fn latency(&self) -> usize {
        self.n
    }

    pub fn reset(&mut self) {
        for ch in 0..2 {
            self.wet_in[ch].fill(0.0);
            self.dry_in[ch].fill(0.0);
            self.output[ch].fill(0.0);
            self.open[ch].fill(1.0);
        }
        self.pos = 0;
        self.count = 0;
    }

    /// `wet` is replaced by its shaped self, delayed by `latency`. `dry` must be aligned with it.
    /// `gate` is the level, as an amplitude, below which a dry bin closes the gate.
    pub fn process(&mut self, wet: [&mut [f32]; 2], dry: [&[f32]; 2], morph: f32, gate: Option<f32>) {
        let [wl, wr] = wet;
        for i in 0..wl.len() {
            let pos = self.pos;
            self.wet_in[0][pos] = wl[i];
            self.wet_in[1][pos] = wr[i];
            self.dry_in[0][pos] = dry[0][i];
            self.dry_in[1][pos] = dry[1][i];
            wl[i] = self.output[0][pos];
            wr[i] = self.output[1][pos];
            self.output[0][pos] = 0.0;
            self.output[1][pos] = 0.0;
            self.pos = (pos + 1) % self.n;
            self.count += 1;
            if self.count == self.hop {
                self.count = 0;
                self.frame(morph, gate);
            }
        }
    }

    fn frame(&mut self, morph: f32, gate: Option<f32>) {
        let n = self.n;
        let half = n / 2;
        // A full-scale sine reads n/4 in its bin.
        let threshold = gate.map(|g| g * n as f32 * 0.25);
        for ch in 0..2 {
            for (src, dst) in [(&self.wet_in[ch], &mut self.wet), (&self.dry_in[ch], &mut self.dry)] {
                let (a, b) = src.split_at(self.pos);
                for (i, x) in b.iter().chain(a.iter()).enumerate() {
                    self.time[i] = x * self.window[i];
                }
                let _ = self.fwd.process_with_scratch(&mut self.time, dst, &mut self.scratch);
            }
            let open = &mut self.open[ch];
            for k in 0..=half {
                let (w, d) = (self.wet[k], self.dry[k]);
                let (mw, md) = (w.norm(), d.norm());
                let mut g = 1.0;
                if let Some(t) = threshold {
                    // Fully open at the threshold, shut 6 dB below it.
                    let want = ((md / t - 0.5) * 2.0).clamp(0.0, 1.0);
                    open[k] += (want - open[k]) * if want > open[k] { 0.8 } else { 0.4 };
                    g = open[k];
                } else {
                    open[k] = 1.0;
                }
                let mag = mw + morph * (md - mw);
                self.wet[k] = if mw > 1e-12 { w * (mag / mw * g) } else { d * (morph * g) };
            }
            self.wet[0].im = 0.0;
            self.wet[half].im = 0.0;
            let _ = self.inv.process_with_scratch(&mut self.wet, &mut self.time, &mut self.scratch);
            let norm = 1.0 / (1.5 * n as f32);
            let (a, b) = self.output[ch].split_at_mut(self.pos);
            for (i, y) in b.iter_mut().chain(a.iter_mut()).enumerate() {
                *y += self.time[i] * self.window[i] * norm;
            }
        }
    }
}
