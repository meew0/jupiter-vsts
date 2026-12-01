//! DSP building blocks: filters, the send effects and the master colouring stages.

use crate::model::{CrunchKind, FxKind, FxUnit};

#[derive(Clone, Copy, Default)]
pub struct OnePole {
    z: f32,
}

impl OnePole {
    #[inline]
    pub fn coef(freq: f32, sr: f32) -> f32 {
        1.0 - (-std::f32::consts::TAU * freq / sr).exp()
    }
    #[inline]
    pub fn lp(&mut self, x: f32, a: f32) -> f32 {
        self.z += a * (x - self.z);
        self.z
    }
    pub fn reset(&mut self) {
        self.z = 0.0;
    }
}

/// Topology-preserving state variable filter (12 dB/oct).
#[derive(Clone, Copy, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
}

#[derive(Clone, Copy)]
pub struct SvfCoef {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}

impl SvfCoef {
    pub fn new(freq: f32, q: f32, sr: f32) -> Self {
        let g = (std::f32::consts::PI * (freq / sr).min(0.49)).tan();
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        Self { a1, a2, a3, k }
    }
}

impl Svf {
    /// Returns (lowpass, highpass).
    #[inline]
    pub fn tick(&mut self, x: f32, c: &SvfCoef) -> (f32, f32) {
        let v3 = x - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, x - c.k * v1 - v2)
    }
    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
}

#[inline]
pub fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-1.5, 1.5);
    x - (4.0 / 27.0) * x * x * x
}

/// Master "crunch" colouring.
#[derive(Default)]
pub struct Crunch {
    hold: [f32; 2],
    phase: f32,
}

impl Crunch {
    pub fn process(&mut self, kind: CrunchKind, amount: f32, l: &mut [f32], r: &mut [f32], sr: f32) {
        let amount = amount.clamp(0.0, 1.0);
        match kind {
            CrunchKind::Tape => {
                let g = 1.0 + amount * 7.0;
                let norm = 1.0 / g.powf(0.55);
                for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                    *a = (*a * g).tanh() * norm;
                    *b = (*b * g).tanh() * norm;
                }
            }
            CrunchKind::Tube => {
                let g = 1.0 + amount * 10.0;
                let norm = 1.0 / g.powf(0.6);
                let f = |x: f32| {
                    let x = x * g;
                    let y = if x >= 0.0 { x.tanh() } else { (0.6 * x).tanh() / 0.6 };
                    y * norm
                };
                for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                    *a = f(*a);
                    *b = f(*b);
                }
            }
            CrunchKind::Fold => {
                let g = 1.0 + amount * 5.0;
                for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                    *a = (*a * g * std::f32::consts::FRAC_PI_2).sin() * 0.8;
                    *b = (*b * g * std::f32::consts::FRAC_PI_2).sin() * 0.8;
                }
            }
            CrunchKind::Bits | CrunchKind::Crush12 => {
                let (target_sr, bits) = if kind == CrunchKind::Bits {
                    (22000.0 * (0.08f32).powf(amount), 8.0 - amount * 3.0)
                } else {
                    (30000.0 * (0.3f32).powf(amount), 12.0 - amount * 2.0)
                };
                let step = (target_sr / sr).min(1.0);
                let q = 2f32.powf(bits - 1.0);
                for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                    self.phase += step;
                    if self.phase >= 1.0 {
                        self.phase -= 1.0;
                        self.hold = [(*a * q).round() / q, (*b * q).round() / q];
                    }
                    *a = self.hold[0];
                    *b = self.hold[1];
                }
            }
        }
    }
}

const FDN: usize = 8;
const FDN_BASE_MS: [f32; FDN] = [29.7, 37.1, 41.1, 43.7, 53.3, 59.9, 67.3, 73.1];

struct DelayLine {
    buf: Vec<f32>,
    idx: usize,
}

impl DelayLine {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(4)], idx: 0 }
    }
    #[inline]
    fn read(&self, delay: usize) -> f32 {
        let n = self.buf.len();
        self.buf[(self.idx + n - delay.clamp(1, n - 1)) % n]
    }
    #[inline]
    fn write(&mut self, v: f32) {
        self.buf[self.idx] = v;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
    }
    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|v| *v = 0.0);
    }
}

/// One send effect unit: either a feedback-delay-network reverb or a stereo echo.
pub struct FxProcessor {
    sr: f32,
    lines: Vec<DelayLine>,
    damp: [OnePole; FDN],
    diffuse: [DelayLine; 2],
    pre: DelayLine,
    echo: [DelayLine; 2],
    echo_lp: [OnePole; 2],
    echo_hp: [OnePole; 2],
    out_lp: [OnePole; 2],
    last_kind: Option<FxKind>,
    was_on: bool,
}

impl FxProcessor {
    pub fn new(sr: f32) -> Self {
        let ms = |m: f32| (m * 0.001 * sr) as usize + 8;
        Self {
            sr,
            lines: FDN_BASE_MS.iter().map(|&m| DelayLine::new(ms(m * 2.6))).collect(),
            damp: [OnePole::default(); FDN],
            diffuse: [DelayLine::new(ms(9.0)), DelayLine::new(ms(13.0))],
            pre: DelayLine::new(ms(80.0)),
            echo: [DelayLine::new(ms(2100.0)), DelayLine::new(ms(2100.0))],
            echo_lp: [OnePole::default(); 2],
            echo_hp: [OnePole::default(); 2],
            out_lp: [OnePole::default(); 2],
            last_kind: None,
            was_on: false,
        }
    }

    pub fn clear(&mut self) {
        self.lines.iter_mut().for_each(|l| l.clear());
        self.diffuse.iter_mut().for_each(|l| l.clear());
        self.pre.clear();
        self.echo.iter_mut().for_each(|l| l.clear());
        self.damp.iter_mut().for_each(|d| d.reset());
        self.echo_lp.iter_mut().for_each(|d| d.reset());
        self.echo_hp.iter_mut().for_each(|d| d.reset());
        self.out_lp.iter_mut().for_each(|d| d.reset());
    }

    /// Processes the send input in place of `in_l`/`in_r` and adds the wet signal to the outputs.
    pub fn process(
        &mut self,
        unit: &FxUnit,
        tempo: f32,
        in_l: &[f32],
        in_r: &[f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
    ) {
        if self.last_kind != Some(unit.kind) {
            if self.last_kind.is_some() {
                self.clear();
            }
            self.last_kind = Some(unit.kind);
        }
        if !unit.on {
            // Do not keep an old tail around to play back when the effect is switched on again.
            if self.was_on {
                self.clear();
                self.was_on = false;
            }
            return;
        }
        self.was_on = true;
        let level = unit.level * unit.level * 1.4;
        if unit.kind.is_reverb() {
            self.reverb(unit, level, in_l, in_r, out_l, out_r);
        } else {
            self.echo(unit, tempo, level, in_l, in_r, out_l, out_r);
        }
    }

    fn reverb(&mut self, unit: &FxUnit, level: f32, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32]) {
        let sr = self.sr;
        let (size, rt_lo, rt_hi, pre_ms, bright): (f32, f32, f32, f32, f32) = match unit.kind {
            FxKind::Room => (0.55, 0.15, 1.3, 2.0, 0.9),
            FxKind::Hall => (1.5, 0.8, 6.0, 22.0, 0.8),
            FxKind::Plate => (0.85, 0.4, 4.5, 6.0, 1.3),
            _ => (2.4, 2.0, 16.0, 40.0, 0.6),
        };
        let rt60: f32 = rt_lo * f32::powf(rt_hi / rt_lo, unit.length.clamp(0.0, 1.0));
        let mut delays = [0usize; FDN];
        let mut gains = [0f32; FDN];
        for i in 0..FDN {
            let secs = FDN_BASE_MS[i] * 0.001 * size;
            delays[i] = ((secs * sr) as usize).max(2);
            gains[i] = 10f32.powf(-3.0 * secs / rt60);
        }
        let damp_a = OnePole::coef((1200.0 * 14f32.powf(unit.tone.clamp(0.0, 1.0)) * bright).min(0.45 * sr), sr);
        let pre = ((pre_ms * 0.001 * sr) as usize).max(1);
        let d0 = (0.0047 * sr) as usize;
        let d1 = (0.0071 * sr) as usize;
        for n in 0..in_l.len() {
            let mut x = 0.5 * (in_l[n] + in_r[n]);
            self.pre.write(x);
            x = self.pre.read(pre);
            // Two series allpass diffusers smear the transients.
            for (dl, d) in self.diffuse.iter_mut().zip([d0, d1]) {
                let z = dl.read(d);
                let v = x + 0.6 * z;
                dl.write(v);
                x = z - 0.6 * v;
            }
            let mut outs = [0f32; FDN];
            let mut sum = 0f32;
            for i in 0..FDN {
                let v = self.damp[i].lp(self.lines[i].read(delays[i]), damp_a) * gains[i];
                outs[i] = v;
                sum += v;
            }
            let mix = sum * (2.0 / FDN as f32);
            for i in 0..FDN {
                self.lines[i].write(outs[i] - mix + x);
            }
            let l = outs[0] - outs[2] + outs[4] - outs[6];
            let r = outs[1] - outs[3] + outs[5] - outs[7];
            out_l[n] += l * level * 0.35;
            out_r[n] += r * level * 0.35;
        }
    }

    fn echo(
        &mut self,
        unit: &FxUnit,
        tempo: f32,
        level: f32,
        in_l: &[f32],
        in_r: &[f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
    ) {
        let sr = self.sr;
        let beat = 60.0 / tempo.clamp(30.0, 300.0);
        let (beats, ping, fb_max) = match unit.kind {
            FxKind::PingPong => (0.5, true, 0.85),
            FxKind::DottedEcho => (0.75, false, 0.8),
            FxKind::Slapback => (0.25, false, 0.55),
            _ => (1.0 / 3.0, true, 0.85),
        };
        let max = self.echo[0].buf.len() - 2;
        let d = ((beats * beat * sr) as usize).clamp(8, max);
        let fb = unit.length.clamp(0.0, 1.0) * fb_max;
        let lp_a = OnePole::coef(600.0 * 25f32.powf(unit.tone.clamp(0.0, 1.0)), sr);
        let hp_a = OnePole::coef(120.0, sr);
        for n in 0..in_l.len() {
            let dl = self.echo[0].read(d);
            let dr = self.echo[1].read(d);
            let fl = self.echo_lp[0].lp(dl, lp_a);
            let fr = self.echo_lp[1].lp(dr, lp_a);
            let fl = fl - self.echo_hp[0].lp(fl, hp_a);
            let fr = fr - self.echo_hp[1].lp(fr, hp_a);
            if ping {
                let mono = 0.5 * (in_l[n] + in_r[n]);
                self.echo[0].write(mono + fr * fb);
                self.echo[1].write(fl * fb);
            } else {
                self.echo[0].write(in_l[n] + fl * fb);
                self.echo[1].write(in_r[n] + fr * fb);
            }
            out_l[n] += dl * level;
            out_r[n] += dr * level;
        }
    }
}
