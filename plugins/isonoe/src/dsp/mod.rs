//! The signal chain: spectral remapper, resonator bank, morph and gate, mix.

pub mod resonator;
pub mod sculpt;
pub mod spectral;

use crate::scales::PitchMap;
use resonator::{ResMode, ResParams, Resonators};
use sculpt::Sculpt;
use spectral::{latency_of, Residual, ShiftMode, Spectral, SpectralParams};

const CHUNK: usize = 64;

/// Everything the chain needs to know for one block, in plain values.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub map: PitchMap,
    /// Frequency of A4, in Hz.
    pub ref_hz: f32,
    /// Offset of the output from the grid, in cents.
    pub tune_cents: f32,

    /// The spectral remapper's way of working, or `None` to leave it out.
    pub shift: Option<ShiftMode>,
    /// Frame layout, 0 (short frames, quick) to 3 (long frames for low notes, precise).
    pub quality: usize,
    pub transpose: f32,
    pub feel: f32,
    pub threshold_cents: f32,
    pub glide_ms: f32,
    pub purify: f32,
    pub focus: f32,
    pub onset_ms: f32,
    pub residual: Residual,
    pub voices: usize,

    pub lo_hz: f32,
    pub hi_hz: f32,
    pub outside_mute: bool,

    pub res_mode: ResMode,
    /// 0 leaves the resonators out, 1 leaves only them.
    pub res_mix: f32,
    pub decay: f32,
    pub keytrack: f32,
    pub tone: f32,
    pub spread: f32,

    pub morph: f32,
    /// Gate threshold in dB, if the gate is on.
    pub gate_db: Option<f32>,

    pub mix: f32,
    pub gain: f32,
    pub limiter: bool,
    /// Whether the input is let in. Closing it lets what is in the chain ring out.
    pub open: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            map: PitchMap::default(),
            ref_hz: 440.0,
            tune_cents: 0.0,
            shift: Some(ShiftMode::Partials),
            quality: 2,
            transpose: 0.0,
            feel: 0.0,
            threshold_cents: 0.0,
            glide_ms: 0.0,
            purify: 0.5,
            focus: 0.0,
            onset_ms: 0.0,
            residual: Residual::Keep,
            voices: 8,
            lo_hz: 40.0,
            hi_hz: 16000.0,
            outside_mute: false,
            res_mode: ResMode::Modal,
            res_mix: 0.0,
            decay: 0.6,
            keytrack: 0.5,
            tone: 0.0,
            spread: 0.3,
            morph: 0.0,
            gate_db: None,
            mix: 1.0,
            gain: 1.0,
            limiter: true,
            open: true,
        }
    }
}

impl Settings {
    fn sculpting(&self) -> bool {
        self.morph > 0.0005 || self.gate_db.is_some()
    }
}

struct Delay {
    buf: [Vec<f32>; 2],
    pos: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        let len = len.next_power_of_two();
        Self { buf: [vec![0.0; len], vec![0.0; len]], pos: 0 }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], delay: usize) {
        let mask = self.buf[0].len() - 1;
        for i in 0..l.len() {
            self.buf[0][self.pos] = l[i];
            self.buf[1][self.pos] = r[i];
            let at = self.pos.wrapping_sub(delay) & mask;
            l[i] = self.buf[0][at];
            r[i] = self.buf[1][at];
            self.pos = (self.pos + 1) & mask;
        }
    }

    fn reset(&mut self) {
        self.buf[0].fill(0.0);
        self.buf[1].fill(0.0);
    }
}

pub struct Chain {
    sr: f32,
    spectral: Spectral,
    resonators: Resonators,
    sculpt: Sculpt,
    /// Delays the dry signal by what the spectral stage takes, then by what the sculpt stage does.
    dry_a: Delay,
    dry_b: Delay,
    shifting: bool,
    sculpting: bool,
    ringing: bool,
    mix: f32,
    res_mix: f32,
    gain: f32,
    limit: f32,
    /// How far the input is open, 0..1.
    door: f32,
}

impl Chain {
    pub fn new(sr: f32) -> Self {
        let sculpt = Sculpt::new(sr);
        Self {
            sr,
            spectral: Spectral::new(sr),
            resonators: Resonators::new(sr),
            dry_a: Delay::new(latency_of(sr, 3) + 1),
            dry_b: Delay::new(sculpt.latency() + 1),
            sculpt,
            shifting: false,
            sculpting: false,
            ringing: false,
            mix: f32::NAN,
            res_mix: 0.0,
            gain: 1.0,
            limit: 1.0,
            door: 1.0,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    pub fn reset(&mut self) {
        self.spectral.reset();
        self.resonators.reset();
        self.sculpt.reset();
        self.dry_a.reset();
        self.dry_b.reset();
        self.limit = 1.0;
    }

    /// The delay through the chain with these settings, in samples.
    pub fn latency(&self, s: &Settings) -> u32 {
        let a = if s.shift.is_some() { latency_of(self.sr, s.quality) } else { 0 };
        let b = if s.sculpting() { self.sculpt.latency() } else { 0 };
        (a + b) as u32
    }

    /// Processes a block in place. `tap` is handed the dry signal as it lines up with the output,
    /// and the output, both as mono, a chunk at a time.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], s: &Settings, mut tap: impl FnMut(&[f32], &[f32])) {
        let ref_offset = 12.0 * (s.ref_hz / 440.0).log2();
        let tune = s.tune_cents / 100.0;

        if s.shift.is_some() != self.shifting {
            self.shifting = s.shift.is_some();
            self.spectral.reset();
        }
        if self.shifting {
            self.spectral.set_quality(s.quality);
        }
        if s.sculpting() != self.sculpting {
            self.sculpting = s.sculpting();
            self.sculpt.reset();
        }
        let ringing = s.res_mix > 0.0005 || self.res_mix > 0.0005;
        if ringing && !self.ringing {
            self.resonators.reset();
        }
        self.ringing = ringing;
        if self.mix.is_nan() {
            self.mix = s.mix;
            self.res_mix = s.res_mix;
            self.gain = s.gain;
            self.door = s.open as u8 as f32;
        }

        let spectral = SpectralParams {
            mode: s.shift.unwrap_or(ShiftMode::Partials),
            map: s.map,
            ref_offset,
            tune,
            transpose: s.transpose,
            feel: s.feel,
            threshold: s.threshold_cents / 100.0,
            glide: s.glide_ms / 1000.0,
            purify: s.purify,
            focus: s.focus,
            onset: s.onset_ms / 1000.0,
            residual: s.residual,
            voices: s.voices,
            lo_hz: s.lo_hz,
            hi_hz: s.hi_hz.max(s.lo_hz * 1.1),
            outside_mute: s.outside_mute,
        };
        let res = ResParams {
            mode: s.res_mode,
            map: s.map,
            offset: ref_offset + tune,
            decay: s.decay,
            keytrack: s.keytrack,
            tone: s.tone,
            spread: s.spread,
            lo_hz: s.lo_hz,
            hi_hz: s.hi_hz,
        };
        let smooth = 1.0 - (-1.0 / (0.008 * self.sr)).exp();
        let release = 1.0 - (-1.0 / (0.12 * self.sr)).exp();
        let shift_delay = if self.shifting { self.spectral.latency() } else { 0 };
        let sculpt_delay = if self.sculpting { self.sculpt.latency() } else { 0 };

        let mut at = 0;
        while at < l.len() {
            let end = (at + CHUNK).min(l.len());
            let (wl, wr) = (&mut l[at..end], &mut r[at..end]);
            let len = wl.len();
            // The input opens and closes over some milliseconds rather than at once. The shifter
            // is given the signal as it is, and told how far the input is open: it closes its
            // own output to match, so that it never has to analyse an edge. An edge is an attack
            // of its own, and would be remapped as one.
            let aim = s.open as u8 as f32;
            let mut gate = [1.0f32; CHUNK];
            if self.door != aim || aim == 0.0 {
                let step = 1.0 / (if s.open { 0.015 } else { 0.03 } * self.sr);
                for g in gate[..len].iter_mut() {
                    self.door = if s.open { (self.door + step).min(1.0) } else { (self.door - step).max(0.0) };
                    // A raised cosine rather than a straight ramp.
                    *g = 0.5 - 0.5 * (std::f32::consts::PI * self.door).cos();
                }
            }
            let (mut dl, mut dr) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
            for i in 0..len {
                dl[i] = wl[i] * gate[i];
                dr[i] = wr[i] * gate[i];
            }
            let (dl, dr) = (&mut dl[..len], &mut dr[..len]);

            if self.shifting {
                self.spectral.process(wl, wr, &gate[..len], &spectral);
            } else {
                wl.copy_from_slice(dl);
                wr.copy_from_slice(dr);
            }
            if ringing {
                let (mut rl, mut rr) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
                rl[..len].copy_from_slice(wl);
                rr[..len].copy_from_slice(wr);
                self.resonators.process(&mut rl[..len], &mut rr[..len], &res);
                for i in 0..len {
                    self.res_mix += (s.res_mix - self.res_mix) * smooth;
                    wl[i] += (rl[i] - wl[i]) * self.res_mix;
                    wr[i] += (rr[i] - wr[i]) * self.res_mix;
                }
            }
            self.dry_a.process(dl, dr, shift_delay);
            if self.sculpting {
                self.sculpt.process([&mut *wl, &mut *wr], [&*dl, &*dr], s.morph, s.gate_db.map(|db| 10f32.powf(db / 20.0)));
            }
            self.dry_b.process(dl, dr, sculpt_delay);

            let mut mono = [0.0f32; CHUNK];
            for i in 0..len {
                self.mix += (s.mix - self.mix) * smooth;
                self.gain += (s.gain - self.gain) * smooth;
                let mut a = (dl[i] + (wl[i] - dl[i]) * self.mix) * self.gain;
                let mut b = (dr[i] + (wr[i] - dr[i]) * self.mix) * self.gain;
                if s.limiter {
                    // Only there to catch a resonance running away: instant down, slow back up.
                    let peak = a.abs().max(b.abs()) * self.limit;
                    if peak > 0.98 {
                        self.limit *= 0.98 / peak;
                    } else {
                        self.limit += (1.0 - self.limit) * release;
                    }
                    a *= self.limit;
                    b *= self.limit;
                }
                wl[i] = a;
                wr[i] = b;
                mono[i] = 0.5 * (a + b);
                dl[i] = 0.5 * (dl[i] + dr[i]);
            }
            tap(dl, &mono[..len]);
            at = end;
        }
    }
}
