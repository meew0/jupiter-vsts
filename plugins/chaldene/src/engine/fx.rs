//! The output chain: saturation, filter, reverb, glue.

use std::f32::consts::{PI, TAU};

use crate::params::{BlockParams, FilterType};

#[inline]
fn coef(time: f32, sr: f32) -> f32 {
    1.0 - (-1.0 / (time * sr).max(1.0)).exp()
}

// ---------- saturation ----------

#[derive(Default)]
struct Saturator {
    lp: [f32; 2],
    dc_x: [f32; 2],
    dc_y: [f32; 2],
    mix: f32,
    drive: f32,
    colour: f32,
    gain: f32,
    comp: f32,
    a: f32,
}

impl Saturator {
    fn update(&mut self, sr: f32) {
        self.gain = 10f32.powf(self.drive * 36.0 / 20.0);
        self.comp = self.gain.powf(-0.55);
        let fc = 1400.0 * 2f32.powf((1.0 - self.colour) * 3.9);
        self.a = 1.0 - (-TAU * fc / sr).exp();
    }

    #[inline]
    fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        if self.mix < 1e-4 {
            return x;
        }
        let (gain, comp, a) = (self.gain, self.comp, self.a);
        let bias = self.colour * 0.35;
        let mut out = [0.0; 2];
        for c in 0..2 {
            let v = x[c] * gain;
            let s = (v + bias * v * v.abs().min(4.0) * 0.5 + bias * 0.4 * v * v / (1.0 + v * v)).tanh();
            self.lp[c] += a * (s - self.lp[c]);
            // Remove the offset the asymmetry introduces.
            let y = self.lp[c] - self.dc_x[c] + 0.9995 * self.dc_y[c];
            self.dc_x[c] = self.lp[c];
            self.dc_y[c] = y;
            out[c] = x[c] + self.mix * (y * comp - x[c]);
        }
        out
    }
}

// ---------- filter ----------

#[derive(Default)]
struct Svf {
    ic1: [f32; 2],
    ic2: [f32; 2],
    freq: f32,
    res: f32,
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
}

impl Svf {
    fn update(&mut self, sr: f32) {
        let g = (PI * (self.freq / sr).min(0.49)).tan();
        self.k = 2.0 - 1.92 * self.res.powf(0.6);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    #[inline]
    fn tick(&mut self, x: [f32; 2], kind: FilterType) -> [f32; 2] {
        if kind == FilterType::Low && self.freq > 19_500.0 && self.res < 0.15 {
            return x;
        }
        let (k, a1, a2, a3) = (self.k, self.a1, self.a2, self.a3);
        let mut out = [0.0; 2];
        for c in 0..2 {
            let v3 = x[c] - self.ic2[c];
            let v1 = a1 * self.ic1[c] + a2 * v3;
            let v2 = self.ic2[c] + a2 * self.ic1[c] + a3 * v3;
            self.ic1[c] = 2.0 * v1 - self.ic1[c];
            self.ic2[c] = 2.0 * v2 - self.ic2[c];
            out[c] = match kind {
                FilterType::Low => v2,
                FilterType::Band => v1 * k.max(0.5),
                FilterType::High => x[c] - k * v1 - v2,
            };
        }
        out
    }
}

// ---------- reverb ----------

const LINES: usize = 8;
const LINE_MS: [f32; LINES] = [31.71, 37.11, 41.27, 47.93, 53.31, 59.89, 67.13, 73.67];
const LFO_HZ: [f32; LINES] = [0.11, 0.17, 0.23, 0.31, 0.13, 0.19, 0.29, 0.37];

struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)], pos: 0 }
    }
    #[inline]
    fn tick(&mut self, x: f32, g: f32) -> f32 {
        let d = self.buf[self.pos];
        let v = x - g * d;
        self.buf[self.pos] = v;
        self.pos = (self.pos + 1) % self.buf.len();
        d + g * v
    }
}

/// A feedback delay network. Past about nine tenths of the decay range the loop gain exceeds one
/// and the tail keeps building, held in check only by the soft limiter inside the loop.
struct Reverb {
    lines: Vec<Vec<f32>>,
    mask: usize,
    pos: usize,
    len: [f32; LINES],
    lp: [f32; LINES],
    hp: [f32; LINES],
    lfo: [f32; LINES],
    diff: [Allpass; 4],
    size: f32,
    decay: f32,
    tone: f32,
    modulation: f32,
    mix: f32,
    fb: [f32; LINES],
    damp: f32,
    hp_a: f32,
    depth: f32,
    scale: f32,
}

impl Reverb {
    fn new(sr: f32) -> Self {
        let max = ((LINE_MS[LINES - 1] * 1.85 / 1000.0 * sr) as usize + 64).next_power_of_two();
        let ap = |ms: f32| Allpass::new((ms / 1000.0 * sr) as usize);
        Self {
            lines: (0..LINES).map(|_| vec![0.0; max]).collect(),
            mask: max - 1,
            pos: 0,
            len: [0.0; LINES],
            lp: [0.0; LINES],
            hp: [0.0; LINES],
            lfo: [0.0, 0.3, 0.6, 0.9, 0.15, 0.45, 0.75, 0.05],
            diff: [ap(4.77), ap(7.31), ap(5.39), ap(8.17)],
            size: 0.6,
            decay: 0.5,
            tone: 0.5,
            modulation: 0.3,
            mix: 0.0,
            fb: [0.0; LINES],
            damp: 1.0,
            hp_a: 0.0,
            depth: 0.0,
            scale: 1.0,
        }
    }

    fn update(&mut self, sr: f32) {
        self.scale = 0.22 + 1.55 * self.size;
        let rt60 = 0.25 * 2f32.powf(self.decay / 0.9 * 7.6);
        let over = ((self.decay - 0.9) / 0.1).max(0.0);
        let fc = 450.0 * 2f32.powf(self.tone * 5.4);
        self.damp = 1.0 - (-TAU * fc.min(0.45 * sr) / sr).exp();
        self.hp_a = 1.0 - (-TAU * 70.0 / sr).exp();
        self.depth = self.modulation * self.modulation * 0.0022 * sr;
        for i in 0..LINES {
            self.fb[i] = if over > 0.0 { 1.0 + 0.06 * over } else { 10f32.powf(-3.0 * (self.len[i] / sr) / rt60) };
        }
    }

    fn clear(&mut self) {
        for l in self.lines.iter_mut() {
            l.fill(0.0);
        }
        self.lp = [0.0; LINES];
        self.hp = [0.0; LINES];
        for a in self.diff.iter_mut() {
            a.buf.fill(0.0);
        }
    }

    #[inline]
    fn tick(&mut self, x: [f32; 2], sr: f32) -> [f32; 2] {
        let (scale, damp, hp_a, depth) = (self.scale, self.damp, self.hp_a, self.depth);

        let il = self.diff[0].tick(x[0], 0.6);
        let il = self.diff[1].tick(il, 0.6);
        let ir = self.diff[2].tick(x[1], 0.6);
        let ir = self.diff[3].tick(ir, 0.6);

        let mut taps = [0f32; LINES];
        let mut sum = 0f32;
        for i in 0..LINES {
            let target = LINE_MS[i] / 1000.0 * sr * scale;
            // Glide to a new size instead of jumping, which would click.
            self.len[i] += (target - self.len[i]) * 0.0004;
            self.lfo[i] += LFO_HZ[i] * (0.5 + self.modulation) / sr;
            if self.lfo[i] >= 1.0 {
                self.lfo[i] -= 1.0;
            }
            // A parabolic stand-in for a sine is plenty for a delay wobble.
            let ph = self.lfo[i] * 2.0 - 1.0;
            let wob = 4.0 * ph * (1.0 - ph.abs());
            let d = (self.len[i] + depth * (1.0 + wob)).clamp(2.0, self.mask as f32 - 2.0);
            let rp = self.pos as f32 - d;
            let rp = if rp < 0.0 { rp + (self.mask + 1) as f32 } else { rp };
            let i0 = rp as usize;
            let fr = rp - i0 as f32;
            let line = &self.lines[i];
            let v = line[i0 & self.mask] * (1.0 - fr) + line[(i0 + 1) & self.mask] * fr;
            let g = self.fb[i];
            self.lp[i] += damp * (v - self.lp[i]);
            self.hp[i] += hp_a * (self.lp[i] - self.hp[i]);
            taps[i] = (self.lp[i] - self.hp[i]) * g;
            sum += taps[i];
        }
        let sum = sum * (2.0 / LINES as f32);
        let (mut l, mut r) = (0f32, 0f32);
        for i in 0..LINES {
            let fb = taps[i] - sum;
            let input = if i % 2 == 0 { il } else { ir };
            let v = input + fb;
            // The soft limiter is what bounds the runaway tail.
            self.lines[i][self.pos] = (v * 0.5).tanh() * 2.0;
            let sign = if (i / 2) % 2 == 0 { 1.0 } else { -1.0 };
            if i % 2 == 0 {
                l += sign * taps[i];
            } else {
                r += sign * taps[i];
            }
        }
        self.pos = (self.pos + 1) & self.mask;
        let wet = 0.5;
        [x[0] + self.mix * (l * wet - x[0]), x[1] + self.mix * (r * wet - x[1])]
    }
}

// ---------- glue ----------

#[derive(Default)]
struct Glue {
    env: f32,
    gain: f32,
    amount: f32,
    target: f32,
    att: f32,
    rel: f32,
    slew: f32,
}

impl Glue {
    fn update(&mut self, sr: f32) {
        self.att = coef(0.006, sr);
        self.rel = coef(0.18, sr);
        self.slew = coef(0.03, sr);
        if self.amount < 1e-4 {
            self.target = 1.0;
            return;
        }
        let db = 10.0 * (self.env + 1e-12).log10();
        // Pull everything towards one level: loud passages down, quiet ones up. Below the noise
        // floor the lift fades out so silence stays silent.
        let mut g_db = ((-20.0 - db) * 0.65).clamp(-24.0, 20.0);
        if g_db > 0.0 {
            g_db *= ((db + 72.0) / 22.0).clamp(0.0, 1.0);
        }
        self.target = 10f32.powf(self.amount * g_db / 20.0);
    }

    #[inline]
    fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        let p = (x[0] * x[0]).max(x[1] * x[1]);
        let c = if p > self.env { self.att } else { self.rel };
        self.env += c * (p - self.env);
        self.gain += self.slew * (self.target - self.gain);
        [x[0] * self.gain, x[1] * self.gain]
    }
}

// ---------- chain ----------

pub struct Fx {
    sr: f32,
    sat: Saturator,
    svf: Svf,
    verb: Reverb,
    glue: Glue,
    kind: FilterType,
    target: BlockParams,
    primed: bool,
    /// Position within the control-rate period, kept across calls.
    tick: usize,
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 {
        x
    } else {
        x.signum() * (0.8 + 0.2 * ((a - 0.8) / 0.2).tanh())
    }
}

impl Fx {
    pub fn new(sr: f32, p: &BlockParams) -> Self {
        Self {
            sr,
            sat: Saturator::default(),
            svf: Svf { freq: 20_000.0, ..Default::default() },
            verb: Reverb::new(sr),
            glue: Glue { gain: 1.0, target: 1.0, ..Default::default() },
            kind: FilterType::Low,
            target: *p,
            primed: false,
            tick: 0,
        }
    }

    pub fn clear(&mut self) {
        self.verb.clear();
        self.svf.ic1 = [0.0; 2];
        self.svf.ic2 = [0.0; 2];
        self.sat.lp = [0.0; 2];
        self.sat.dc_x = [0.0; 2];
        self.sat.dc_y = [0.0; 2];
        self.glue.env = 0.0;
        self.glue.gain = 1.0;
    }

    pub fn set(&mut self, p: &BlockParams) {
        self.target = *p;
        self.kind = p.filter_type;
        if !self.primed {
            self.primed = true;
            self.sat.mix = p.sat_mix;
            self.sat.drive = p.sat_drive;
            self.sat.colour = p.sat_colour;
            self.svf.freq = p.filter_freq;
            self.svf.res = p.filter_res;
            self.verb.mix = p.verb_mix;
            self.verb.size = p.verb_size;
            self.verb.decay = p.verb_decay;
            self.verb.tone = p.verb_tone;
            self.verb.modulation = p.verb_mod;
            let scale = 0.22 + 1.55 * p.verb_size;
            for i in 0..LINES {
                self.verb.len[i] = LINE_MS[i] / 1000.0 * self.sr * scale;
            }
            self.glue.amount = p.glue;
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        const PERIOD: usize = 16;
        let sr = self.sr;
        let k = coef(0.02, sr / PERIOD as f32);
        let t = self.target;
        for i in 0..l.len() {
            if self.tick == 0 {
                // Parameters glide at control rate; the derived coefficients follow. The period
                // runs on across calls, so being handed the audio in small pieces changes nothing.
                self.sat.mix += k * (t.sat_mix - self.sat.mix);
                self.sat.drive += k * (t.sat_drive - self.sat.drive);
                self.sat.colour += k * (t.sat_colour - self.sat.colour);
                self.svf.freq *= (t.filter_freq / self.svf.freq.max(1.0)).powf(k);
                self.svf.res += k * (t.filter_res - self.svf.res);
                self.verb.mix += k * (t.verb_mix - self.verb.mix);
                self.verb.size += k * (t.verb_size - self.verb.size);
                self.verb.decay += k * (t.verb_decay - self.verb.decay);
                self.verb.tone += k * (t.verb_tone - self.verb.tone);
                self.verb.modulation += k * (t.verb_mod - self.verb.modulation);
                self.glue.amount += k * (t.glue - self.glue.amount);
                self.sat.update(sr);
                self.svf.update(sr);
                self.verb.update(sr);
                self.glue.update(sr);
            }
            self.tick = (self.tick + 1) % PERIOD;
            let mut x = [l[i], r[i]];
            x = self.sat.tick(x);
            x = self.svf.tick(x, self.kind);
            x = self.verb.tick(x, sr);
            x = self.glue.tick(x);
            l[i] = x[0];
            r[i] = x[1];
        }
    }

    /// The last stage, after the output gain: keeps peaks from leaving the rails.
    pub fn limit(l: &mut [f32], r: &mut [f32]) {
        for v in l.iter_mut().chain(r.iter_mut()) {
            *v = soft_clip(*v);
        }
    }
}
