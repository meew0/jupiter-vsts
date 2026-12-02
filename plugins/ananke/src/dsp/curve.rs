//! The arrival curve: when each frequency comes out of the line.
//!
//! A [`Curve`] is the shape alone, a value between 0 (first to arrive) and 1 (last) for every
//! frequency, given by a physical law or drawn by hand, and optionally cut into steps by pitch.
//! A [`KernelSpec`] adds what turns the shape into delays: a distance for an open path, or a note
//! for a closed loop. A [`Plan`] is a spec worked out, ready to be asked for the delay at any
//! frequency; the kernel designer and the editor's chart both read it.

use std::f64::consts::TAU;

/// The points of a drawn curve: six per octave over ten octaves from [`F_MIN`].
pub const POINTS: usize = 61;
pub const F_MIN: f32 = 20.0;
pub const OCTAVES: f32 = 10.0;
pub const F_MAX: f32 = 20480.0;
/// The longest a path may take from its first arrival to its last.
pub const MAX_SECONDS: f32 = 4.0;
/// Semitone cells for stepped curves, by MIDI note number.
const CELLS: usize = 140;

/// Corner frequencies of the highpass that keeps the feedback free of DC.
pub const PATH_DC_HZ: f32 = 20.0;
pub const LOOP_DC_HZ: f32 = 3.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Law {
    /// Delay falls as 1/sqrt(f): whistlers in the magnetosphere, and bending waves in ice, plates
    /// and bars. High frequencies arrive first.
    Whistler,
    /// The whistler law with its gyrofrequency term: one frequency, the nose, arrives first and
    /// both sides trail behind it.
    Nose,
    /// Delay falls as 1/f^2: radio pulses through interstellar plasma.
    Pulsar,
    /// A waveguide above its cutoff: everything arrives together except what lies just above
    /// the cutoff, which crawls.
    Pipe,
    /// A helical spring below its transition frequency: lows first, and ever slower towards the
    /// transition.
    Spring,
    /// Delay grows with f: swell on deep water. Low frequencies arrive first.
    Swell,
    /// The same time for every octave: no medium's law, but the musical one.
    Even,
    /// Drawn by hand.
    Drawn,
}

impl Law {
    /// What the shape control sets for this law, if anything.
    pub fn shape_name(self) -> Option<&'static str> {
        match self {
            Law::Nose => Some("Nose"),
            Law::Pipe => Some("Cutoff"),
            Law::Spring => Some("Turn"),
            Law::Even => Some("Bend"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Steps {
    Off,
    Semitones,
    Scale,
    Octaves,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spacing {
    /// Each step arrives when the curve says its note does.
    Curve,
    /// The steps arrive one after another at equal intervals, in the order the curve gives.
    Even,
}

/// The shape of the arrival curve, without any time scale.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Curve {
    pub law: Law,
    /// The law's own parameter, 0 to 1 (see [`Law::shape_name`]).
    pub shape: f32,
    pub reverse: bool,
    /// The band the law is spread over; outside it the curve holds its edge values.
    pub lo: f32,
    pub hi: f32,
    pub drawn: [f32; POINTS],
    pub steps: Steps,
    pub spacing: Spacing,
    /// The curve is squeezed into one octave and repeats in every octave.
    pub wrap: bool,
    /// Pitch class of the root, 0 = C.
    pub root: u8,
    /// The scale's pitch classes relative to the root (bit 0 is the root).
    pub scale: u16,
}

impl Default for Curve {
    fn default() -> Self {
        Self { law: Law::Whistler, shape: 0.5, reverse: false, lo: 100.0, hi: 12000.0, drawn: std::array::from_fn(|i| 1.0 - i as f32 / (POINTS - 1) as f32), steps: Steps::Off, spacing: Spacing::Curve, wrap: false, root: 0, scale: 0b1010_1011_0101 }
    }
}

pub fn note_hz(note: f64) -> f64 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

pub fn hz_note(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// A curve prepared for evaluation.
#[derive(Clone)]
pub struct Profile {
    curve: Curve,
    /// For a loop: the fundamental, which takes the place of the low edge so that the pattern of
    /// partials is the same on every key.
    origin: Option<f64>,
    raw_min: f64,
    raw_span: f64,
    slopes: [f32; POINTS],
    stepped: bool,
    cells: [f32; CELLS],
    top: f32,
}

impl Profile {
    pub fn new(curve: &Curve, origin: Option<f32>) -> Self {
        let mut curve = *curve;
        curve.lo = curve.lo.clamp(10.0, 20000.0);
        curve.hi = curve.hi.max(curve.lo * 1.5);
        let mut p = Self { curve, origin: origin.map(f64::from), raw_min: 0.0, raw_span: 1.0, slopes: [0.0; POINTS], stepped: false, cells: [0.0; CELLS], top: 1.0 };
        if curve.law == Law::Drawn {
            p.slopes = pchip_slopes(&curve.drawn);
        } else {
            let (mut min, mut max) = (f64::MAX, f64::MIN);
            for i in 0..=512 {
                let v = p.raw(i as f64 / 512.0);
                min = min.min(v);
                max = max.max(v);
            }
            p.raw_min = min;
            p.raw_span = (max - min).max(1e-12);
        }
        if curve.steps != Steps::Off {
            p.build_cells();
        }
        p
    }

    /// The law at position `x` across its band, in its own units.
    fn raw(&self, x: f64) -> f64 {
        let c = &self.curve;
        let ratio = (c.hi / c.lo) as f64;
        // Frequency relative to the low edge.
        let q = ratio.powf(x);
        let shape = c.shape.clamp(0.0, 1.0) as f64;
        match c.law {
            Law::Whistler => q.powf(-0.5),
            Law::Pulsar => q.powi(-2),
            Law::Swell => q,
            Law::Nose => {
                // The nose sits at a quarter of the gyrofrequency.
                let gyro = 4.0 * ratio.powf(0.2 + 0.7 * shape);
                let q = q.min(0.7 * gyro);
                q.powf(-0.5) * (1.0 - q / gyro).powf(-1.5)
            }
            Law::Pipe => {
                let cutoff = ratio.powf(0.05 + 0.7 * shape);
                let q = q.max(1.03 * cutoff);
                1.0 / (1.0 - (cutoff / q).powi(2)).sqrt()
            }
            Law::Spring => {
                // The group delay of a stretched allpass, as in models of spring reverbs.
                let turn = ratio.powf(0.35 + 0.65 * shape);
                let a = 0.62;
                (1.0 - a * a) / (1.0 + a * a + 2.0 * a * (std::f64::consts::PI * (q / turn).min(1.0)).cos())
            }
            Law::Even => 1.0 - x.powf((4.0 * (shape - 0.5)).exp2()),
            Law::Drawn => 0.0,
        }
    }

    /// The curve at position `x` (0 to 1 across its band), before any stepping.
    pub fn base(&self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        let v = if self.curve.law == Law::Drawn { pchip(&self.curve.drawn, &self.slopes, x) } else { (self.raw(x) - self.raw_min) / self.raw_span };
        let v = v.clamp(0.0, 1.0);
        if self.curve.reverse {
            1.0 - v
        } else {
            v
        }
    }

    /// Where a frequency lies across the band of the curve.
    pub fn pos(&self, f: f64) -> f64 {
        let f = f.max(1e-3);
        let c = &self.curve;
        if c.wrap {
            let root = self.origin.unwrap_or_else(|| note_hz(c.root as f64));
            // A hair of tolerance so that the root itself is the start of its octave, not the end
            // of the one below.
            return ((f / root).log2() + 1e-6).rem_euclid(1.0);
        }
        let (lo, span) = if c.law == Law::Drawn { (F_MIN as f64, OCTAVES as f64 * std::f64::consts::LN_2) } else { (c.lo as f64, ((c.hi / c.lo) as f64).ln()) };
        let lo = self.origin.unwrap_or(lo);
        ((f / lo).ln() / span).clamp(0.0, 1.0)
    }

    /// The note that owns the semitone `s` under the curve's stepping.
    fn owner(&self, s: i32) -> i32 {
        let c = &self.curve;
        let root = c.root as i32;
        match c.steps {
            Steps::Scale if c.scale & 0xfff != 0 => {
                for d in 0..12 {
                    for n in [s - d, s + d] {
                        if c.scale & (1 << (n - root).rem_euclid(12)) != 0 {
                            return n;
                        }
                    }
                }
                s
            }
            Steps::Octaves => s - (s - root).rem_euclid(12),
            _ => s,
        }
    }

    fn build_cells(&mut self) {
        self.stepped = true;
        let mut base = [0.0f32; CELLS];
        for s in 0..CELLS {
            base[s] = self.base(self.pos(note_hz(self.owner(s as i32) as f64))) as f32;
        }
        if self.curve.spacing == Spacing::Curve {
            self.cells = base;
            return;
        }
        // Equal intervals: every distinct value of the curve is one step, in order.
        let mut sorted = base;
        sorted.sort_by(|a, b| a.total_cmp(b));
        let mut ranks = [0.0f32; CELLS];
        let mut count = 0;
        for v in sorted {
            if count == 0 || v - ranks[count - 1] > 1e-4 {
                ranks[count] = v;
                count += 1;
            }
        }
        for s in 0..CELLS {
            let rank = ranks[..count].iter().position(|r| (r - base[s]).abs() <= 1e-4).unwrap_or(0);
            self.cells[s] = rank as f32;
        }
        self.top = (count - 1) as f32;
    }

    /// The largest value [`Profile::at`] can give: 1, or the number of intervals for steps at
    /// equal intervals.
    pub fn top(&self) -> f64 {
        self.top as f64
    }

    pub fn stepped(&self) -> bool {
        self.stepped
    }

    /// Whether the values count steps (at equal intervals) instead of following the curve.
    pub fn counted(&self) -> bool {
        self.stepped && self.curve.spacing == Spacing::Even
    }

    /// The curve at a frequency, steps included: 0 to [`Profile::top`].
    pub fn at(&self, f: f64) -> f64 {
        if self.stepped {
            let s = hz_note(f.max(1e-3)).round().clamp(0.0, (CELLS - 1) as f64) as usize;
            self.cells[s] as f64
        } else {
            self.base(self.pos(f))
        }
    }
}

/// Slopes for a monotone cubic through equally spaced points: smooth, and never overshooting
/// what was drawn.
fn pchip_slopes(y: &[f32; POINTS]) -> [f32; POINTS] {
    let mut m = [0.0f32; POINTS];
    let d = |i: usize| y[i + 1] - y[i];
    m[0] = d(0);
    m[POINTS - 1] = d(POINTS - 2);
    for i in 1..POINTS - 1 {
        let (a, b) = (d(i - 1), d(i));
        m[i] = if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) };
    }
    m
}

fn pchip(y: &[f32; POINTS], m: &[f32; POINTS], x: f64) -> f64 {
    let u = x.clamp(0.0, 1.0) * (POINTS - 1) as f64;
    let i = (u.floor() as usize).min(POINTS - 2);
    let t = u - i as f64;
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * y[i] as f64 + (t3 - 2.0 * t2 + t) * m[i] as f64 + (-2.0 * t3 + 3.0 * t2) * y[i + 1] as f64 + (t3 - t2) * m[i + 1] as f64
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// An open path. `unit` is the time in seconds from the first arrival to the last, or the
    /// time from one step to the next for steps at equal intervals. With an anchor, it is the
    /// time at which that frequency arrives instead.
    Path { unit: f32, anchor: Option<f32> },
    /// A closed loop tuned to `f0`. `amount` is how far the fastest frequencies are ahead: 0 is a
    /// plain string, towards 1 the partials spread like those of a bar. `half` is for feedback
    /// of inverted sign, where the loop has to be half as long for the same pitch. `damping` is
    /// the corner of the lowpass in the loop, whose lag the tuning makes up for.
    Loop { f0: f32, amount: f32, half: bool, damping: f32 },
}

/// Everything a kernel is designed from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct KernelSpec {
    pub curve: Curve,
    pub kind: Kind,
    pub sr: f32,
}

/// The phase, in cycles, that the filters in a loop add at `f` (negative: a lag).
pub fn loop_filter_cycles(f: f64, damping: f64, dc: f64, sr: f64) -> f64 {
    let w = TAU * (f / sr).min(0.5);
    let b = 1.0 - lowpass_coeff(damping as f32, sr as f32) as f64;
    let r = dc_coeff(dc as f32, sr as f32) as f64;
    let lowpass = -(b * w.sin()).atan2(1.0 - b * w.cos());
    let highpass = w.sin().atan2(1.0 - w.cos()) - (r * w.sin()).atan2(1.0 - r * w.cos());
    (lowpass + highpass) / TAU
}

/// The coefficient `a` of the one-pole lowpass `y += a * (x - y)`.
pub fn lowpass_coeff(cutoff: f32, sr: f32) -> f32 {
    1.0 - (-std::f32::consts::TAU * (cutoff / sr).min(0.45)).exp()
}

/// The pole of the DC blocker `y = x - x1 + r * y1`.
pub fn dc_coeff(cutoff: f32, sr: f32) -> f32 {
    1.0 - std::f32::consts::TAU * cutoff / sr
}

/// A spec worked out into delays.
#[derive(Clone)]
pub struct Plan {
    pub profile: Profile,
    kind: Kind,
    sr: f64,
    /// Seconds per unit of the profile (path), or the length of the loop in seconds.
    scale: f64,
}

impl Plan {
    pub fn new(spec: &KernelSpec) -> Self {
        let sr = spec.sr as f64;
        match spec.kind {
            Kind::Path { unit, anchor } => {
                let profile = Profile::new(&spec.curve, None);
                let mut scale = unit.max(0.0) as f64;
                if let (Some(anchor), false) = (anchor, profile.counted()) {
                    let at = profile.at(anchor as f64);
                    if at > 0.05 {
                        scale /= at;
                    }
                }
                let top = profile.top();
                if scale * top > MAX_SECONDS as f64 {
                    scale = MAX_SECONDS as f64 / top;
                }
                Self { profile, kind: spec.kind, sr, scale }
            }
            Kind::Loop { f0, half, damping, .. } => {
                let profile = Profile::new(&spec.curve, Some(f0));
                let mut plan = Self { profile, kind: spec.kind, sr, scale: 1.0 };
                let f0 = f0 as f64;
                // The first resonance is where the phase around the loop, filters included, comes
                // to one cycle (or half of one against inverted feedback).
                let steps = 512;
                let mut cycles = 0.0;
                for i in 0..steps {
                    cycles += plan.relative((i as f64 + 0.5) / steps as f64 * f0) * f0 / steps as f64;
                }
                let target = if half { 0.5 } else { 1.0 } + loop_filter_cycles(f0, damping as f64, LOOP_DC_HZ as f64, sr);
                plan.scale = (target / cycles).max(2.0 / sr);
                plan
            }
        }
    }

    /// The delay of a loop at `f` as a fraction of its longest.
    fn relative(&self, f: f64) -> f64 {
        let amount = match self.kind {
            Kind::Loop { amount, .. } => amount.clamp(0.0, 0.98) as f64,
            _ => 0.0,
        };
        let top = self.profile.top();
        let c = if top > 0.0 { self.profile.at(f) / top } else { 1.0 };
        1.0 - amount * (1.0 - c)
    }

    /// The delay in seconds at a frequency.
    pub fn tau(&self, f: f64) -> f64 {
        match self.kind {
            Kind::Path { .. } => self.scale * self.profile.at(f),
            // Never less than a sample and a half: the loop needs its output a sample ahead.
            Kind::Loop { .. } => (self.scale * self.relative(f)).max(1.5 / self.sr),
        }
    }

    /// Seconds for one unit of the profile: where a curve value of 1 arrives on a path.
    pub fn unit(&self) -> f64 {
        self.scale
    }

    /// The longest delay there can be, in seconds.
    pub fn longest(&self) -> f64 {
        match self.kind {
            Kind::Path { .. } => self.scale * self.profile.top(),
            Kind::Loop { .. } => self.scale,
        }
    }

    /// The first resonances of a loop, in Hz.
    pub fn partials(&self, out: &mut Vec<f32>, count: usize) {
        out.clear();
        let Kind::Loop { f0, half, damping, .. } = self.kind else { return };
        let (f0, top) = (f0 as f64, self.sr * 0.5);
        let df = f0 / 48.0;
        let lag = |f: f64| loop_filter_cycles(f, damping as f64, LOOP_DC_HZ as f64, self.sr);
        let mut target = if half { 0.5 } else { 1.0 };
        let (mut f, mut cycles) = (0.0, 0.0);
        while f < top && out.len() < count {
            let step = self.tau(f + 0.5 * df) * df;
            let now = cycles + step - lag(f + df);
            if now >= target {
                let before = cycles - lag(f);
                let t = ((target - before) / (now - before).max(1e-12)).clamp(0.0, 1.0);
                out.push((f + t * df) as f32);
                target += 1.0;
            }
            cycles += step;
            f += df;
        }
    }
}
