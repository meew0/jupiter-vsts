//! The resonator bank: one resonator per note the map lets sounds land on, driven by the signal.
//!
//! `Modal` resonators ring on one frequency each, like a struck bar or a glass; `String`
//! resonators are tuned feedback delays that ring on a note and all its harmonics.

use std::f32::consts::TAU;

use crate::scales::PitchMap;

/// The lowest note with a resonator.
pub const NOTE_LO: i32 = 16;
/// Resonators, one per note from `NOTE_LO` up. A multiple of eight.
pub const SLOTS: usize = 112;
const CHUNK: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResMode {
    Modal,
    String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ResParams {
    pub mode: ResMode,
    pub map: PitchMap,
    /// Offset of the resonators from 440 Hz tuning, in semitones.
    pub offset: f32,
    /// Time for middle C to fall by 60 dB, in seconds.
    pub decay: f32,
    /// How much faster high notes die away than low ones (0..1).
    pub keytrack: f32,
    /// Darker (-1) to brighter (1).
    pub tone: f32,
    /// How far notes are spread across the stereo field (0..1).
    pub spread: f32,
    pub lo_hz: f32,
    pub hi_hz: f32,
}

struct Line {
    buf: [Vec<f32>; 2],
    lp: [f32; 2],
    delay: f32,
    feedback: f32,
    damp: f32,
    /// Samples left until a silenced string has rung out and can be skipped.
    alive: usize,
    /// How hard the string is ringing.
    env: f32,
}

pub struct Resonators {
    sr: f32,
    key: Option<ResParams>,
    // Modal state: one complex one-pole per note and channel.
    re: [[f32; SLOTS]; 2],
    im: [[f32; SLOTS]; 2],
    cr: [f32; SLOTS],
    ci: [f32; SLOTS],
    // Shared by both kinds.
    gain: [f32; SLOTS],
    gain_to: [f32; SLOTS],
    /// The gain in use: `gain`, held back where a resonator already rings harder than the input
    /// warrants.
    drive: [f32; SLOTS],
    /// Peak level of the input, falling slowly.
    env: f32,
    pan: [[f32; SLOTS]; 2],
    level: f32,
    level_to: f32,
    lines: Vec<Line>,
    write: usize,
    mask: usize,
    mode: ResMode,
}

impl Resonators {
    pub fn new(sr: f32) -> Self {
        let lowest = 440.0 * ((NOTE_LO as f32 - 69.0 - 2.0) / 12.0).exp2();
        let len = ((sr / lowest) as usize + 8).next_power_of_two();
        let lines = (0..SLOTS).map(|_| Line { buf: [vec![0.0; len], vec![0.0; len]], lp: [0.0; 2], delay: 8.0, feedback: 0.0, damp: 0.0, alive: 0, env: 0.0 }).collect();
        Self {
            sr,
            key: None,
            re: [[0.0; SLOTS]; 2],
            im: [[0.0; SLOTS]; 2],
            cr: [0.0; SLOTS],
            ci: [0.0; SLOTS],
            gain: [0.0; SLOTS],
            gain_to: [0.0; SLOTS],
            drive: [0.0; SLOTS],
            env: 0.0,
            pan: [[1.0; SLOTS]; 2],
            level: 0.0,
            level_to: 0.0,
            lines,
            write: 0,
            mask: len - 1,
            mode: ResMode::Modal,
        }
    }

    pub fn reset(&mut self) {
        self.re = [[0.0; SLOTS]; 2];
        self.im = [[0.0; SLOTS]; 2];
        for line in self.lines.iter_mut() {
            line.buf[0].fill(0.0);
            line.buf[1].fill(0.0);
            line.lp = [0.0; 2];
            line.alive = 0;
        }
        self.gain = self.gain_to;
        self.drive = self.gain_to;
        self.level = self.level_to;
        self.env = 0.0;
    }

    fn configure(&mut self, p: &ResParams) {
        if self.key.as_ref() == Some(p) {
            return;
        }
        if p.mode != self.mode {
            self.mode = p.mode;
            self.re = [[0.0; SLOTS]; 2];
            self.im = [[0.0; SLOTS]; 2];
            for line in self.lines.iter_mut() {
                line.alive = 0;
                line.lp = [0.0; 2];
                line.buf[0].fill(0.0);
                line.buf[1].fill(0.0);
            }
        }
        let first = self.key.is_none();
        self.key = Some(*p);
        let sr = self.sr;
        let top = match p.mode {
            ResMode::Modal => sr * 0.45,
            ResMode::String => sr / 6.0,
        };
        let mut active = 0;
        for i in 0..SLOTS {
            let note = NOTE_LO + i as i32;
            let f = 440.0 * ((note as f32 - 69.0 + p.offset) / 12.0).exp2();
            let on = p.map.lands_on(note) && f >= p.lo_hz && f <= p.hi_hz && f < top;
            active += on as usize;
            let mut t60 = (p.decay * (261.63 / f).powf(p.keytrack)).clamp(0.004, 60.0);
            if !on {
                // A note that was switched off dies away quickly instead of stopping dead.
                t60 = t60.min(0.25);
            }
            let tilt = (10.0f32).powf(p.tone * 4.5 * (f / 440.0).log2() / 20.0).clamp(0.05, 8.0);
            // Notes take turns left and right of the middle, further out the higher they are.
            let side = p.spread * (note as f32 * 2.399_963).sin();
            self.pan[0][i] = (1.0 - side).min(1.0);
            self.pan[1][i] = (1.0 + side).min(1.0);
            match p.mode {
                ResMode::Modal => {
                    let f = f.min(top);
                    let r = (-6.9078 / (t60 * sr)).exp();
                    let w = TAU * f / sr;
                    self.cr[i] = r * w.cos();
                    self.ci[i] = r * w.sin();
                    // Steady noise comes out equally loud whatever the decay.
                    let norm = (2.0 * (1.0 - r * r)).sqrt();
                    self.gain_to[i] = if on { norm * tilt } else { 0.0 };
                }
                ResMode::String => {
                    let f = f.clamp(10.0, top);
                    let g = (10.0f32).powf(-3.0 / (f * t60)).min(0.99995);
                    let a = (0.45 - 0.4 * p.tone).clamp(0.02, 0.9);
                    let w = TAU * f / sr;
                    // The loop filter delays the fundamental a little; take that off the line.
                    let lag = (a * w.sin()).atan2(1.0 - a * w.cos()) / w;
                    let line = &mut self.lines[i];
                    line.delay = (sr / f - lag).max(1.5);
                    line.feedback = g;
                    line.damp = a;
                    if on {
                        line.alive = usize::MAX;
                    } else if line.alive == usize::MAX {
                        line.alive = (0.6 * sr) as usize;
                    }
                    let norm = (1.0 - g * g).sqrt();
                    self.gain_to[i] = if on { norm * tilt } else { 0.0 };
                }
            }
        }
        self.level_to = match p.mode {
            ResMode::Modal => 0.55,
            ResMode::String => 0.42,
        } / (active.max(1) as f32).sqrt();
        if first {
            self.gain = self.gain_to;
            self.level = self.level_to;
        }
    }

    /// Replaces the signal with what the resonators make of it.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], p: &ResParams) {
        self.configure(p);
        let mut at = 0;
        while at < l.len() {
            let end = (at + CHUNK).min(l.len());
            let (cl, cr) = (&mut l[at..end], &mut r[at..end]);
            let len = cl.len();
            let k = 1.0 - (-(len as f32) / (0.012 * self.sr)).exp();
            let peak = cl.iter().chain(cr.iter()).fold(0.0f32, |a, x| a.max(x.abs()));
            self.env = peak.max(self.env * (-(len as f32) / (0.3 * self.sr)).exp());
            let level_from = self.level;
            self.level += (self.level_to - self.level) * k;
            match self.mode {
                ResMode::Modal => self.modal(cl, cr, k),
                ResMode::String => self.strings(cl, cr, k),
            }
            for s in 0..len {
                let g = level_from + (self.level - level_from) * (s + 1) as f32 / len as f32;
                cl[s] *= g;
                cr[s] *= g;
            }
            at = end;
        }
    }

    fn modal(&mut self, l: &mut [f32], r: &mut [f32], k: f32) {
        for i in 0..SLOTS {
            self.gain[i] += (self.gain_to[i] - self.gain[i]) * k;
        }
        // A resonator fed its own note steadily would grow far louder than one fed noise. Its
        // drive is cut back as it rings past the level of the input; the ring itself is left
        // alone, so tails are unaffected.
        let limit = (self.env * 1.2).powi(2) + 1e-18;
        for i in 0..SLOTS {
            let power = (self.re[0][i].powi(2) + self.im[0][i].powi(2)).max(self.re[1][i].powi(2) + self.im[1][i].powi(2));
            let over = (limit / (power + 1e-18)).min(1.0);
            self.drive[i] = self.gain[i] * over * over.sqrt();
        }
        let (cr, ci, gain) = (&self.cr, &self.ci, &self.drive);
        for (ch, buf) in [l, r].into_iter().enumerate() {
            let (re, im, pan) = (&mut self.re[ch], &mut self.im[ch], &self.pan[ch]);
            for x in buf.iter_mut() {
                let input = *x + 1e-18;
                let mut acc = [0.0f32; 8];
                for c in 0..SLOTS / 8 {
                    for j in 0..8 {
                        let i = c * 8 + j;
                        let (a, b) = (re[i], im[i]);
                        let nr = cr[i] * a - ci[i] * b + input * gain[i];
                        let ni = cr[i] * b + ci[i] * a;
                        re[i] = nr;
                        im[i] = ni;
                        acc[j] += ni * pan[i];
                    }
                }
                *x = acc.iter().sum();
            }
        }
    }

    fn strings(&mut self, l: &mut [f32], r: &mut [f32], k: f32) {
        let len = l.len();
        let mut dry = [[0.0f32; CHUNK]; 2];
        dry[0][..len].copy_from_slice(l);
        dry[1][..len].copy_from_slice(r);
        l.fill(0.0);
        r.fill(0.0);
        let mask = self.mask;
        let limit = self.env * 1.5 + 1e-9;
        for i in 0..SLOTS {
            self.gain[i] += (self.gain_to[i] - self.gain[i]) * k;
            let line = &mut self.lines[i];
            let from = self.drive[i];
            self.drive[i] = self.gain[i] * (limit / (line.env + 1e-9)).min(1.0).powi(3);
            let step = (self.drive[i] - from) / len as f32;
            if line.alive == 0 {
                continue;
            }
            if line.alive != usize::MAX {
                line.alive = line.alive.saturating_sub(len);
                if line.alive == 0 {
                    line.buf[0].fill(0.0);
                    line.buf[1].fill(0.0);
                    line.lp = [0.0; 2];
                    line.env = 0.0;
                    continue;
                }
            }
            let mut top = 0.0f32;
            let whole = line.delay as usize;
            let frac = line.delay - whole as f32;
            let (fb, damp) = (line.feedback, line.damp);
            for (ch, out) in [&mut *l, &mut *r].into_iter().enumerate() {
                let buf = &mut line.buf[ch];
                let mut lp = line.lp[ch];
                let pan = self.pan[ch][i];
                let mut g = from;
                let mut w = self.write;
                for s in 0..len {
                    g += step;
                    let a = buf[w.wrapping_sub(whole) & mask];
                    let b = buf[w.wrapping_sub(whole + 1) & mask];
                    let d = a + frac * (b - a);
                    lp = d + damp * (lp - d);
                    buf[w] = dry[ch][s] * g + fb * lp + 1e-18;
                    out[s] += lp * pan;
                    top = top.max(lp.abs());
                    w = (w + 1) & mask;
                }
                line.lp[ch] = lp;
            }
            line.env = top.max(line.env * 0.9);
        }
        self.write = (self.write + len) & mask;
    }
}
