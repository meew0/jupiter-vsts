//! The cold head: the cryocooler on top of the magnet that keeps the helium cold and never
//! stops, scan or no scan.
//!
//! It is a Gifford-McMahon refrigerator. A rotary valve driven by a mains-synchronous motor
//! connects the displacer alternately to the high and the low pressure side of a helium
//! compressor, a little more than once per second (72 rpm on 60 Hz mains). Recordings show,
//! per cycle:
//!
//! * an **intake** stroke: a hiss with a fast onset that gets duller as it dies away over a
//!   few hundred milliseconds, while the pressures equalize;
//! * an **exhaust** stroke a little under half a cycle later: softer, slower, darker;
//! * a short pitched **chirp** in the low mids at each stroke, gliding down, often doubled;
//! * a faint **knock** of the displacer;
//! * a steady bed of compressor **hum** and rumble.

use super::body::soft;

#[derive(Clone, Copy)]
pub struct ColdCtl {
    /// Cycle period in seconds.
    pub period: f32,
    /// Where the chirp lands, in Hz.
    pub chirp_hz: f32,
    /// Decay time of the intake hiss in seconds.
    pub tau: f32,
    /// Centre of the hiss at its brightest, in Hz.
    pub bright_hz: f32,
    /// Level of the exhaust stroke relative to the intake stroke.
    pub exhaust: f32,
    /// Intake hiss, exhaust hiss, chirp, knock, hum.
    pub layers: [f32; 5],
    pub width: f32,
}

/// A state variable filter that stays stable with its cutoff anywhere below Nyquist.
#[derive(Clone, Copy, Default)]
struct Svf {
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    ic1: f32,
    ic2: f32,
}

impl Svf {
    fn set(&mut self, sr: f32, hz: f32, q: f32) {
        let g = (std::f32::consts::PI * (hz / sr).clamp(1e-4, 0.49)).tan();
        self.k = 1.0 / q;
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    /// Returns (low-pass, band-pass).
    #[inline]
    fn tick(&mut self, x: f32) -> (f32, f32) {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1)
    }
}

/// An envelope with a rise and a fall: the difference of two decaying exponentials.
#[derive(Clone, Copy, Default)]
struct Env {
    slow: f32,
    fast: f32,
}

impl Env {
    fn trigger(&mut self, amount: f32) {
        self.slow += amount;
        self.fast += amount;
    }

    #[inline]
    fn step(&mut self, d_slow: f32, d_fast: f32) -> f32 {
        self.slow *= d_slow;
        self.fast *= d_fast;
        self.slow - self.fast
    }
}

#[derive(Clone, Copy, Default)]
struct Stroke {
    /// Control ticks since the valve opened.
    age: u32,
    hiss: Env,
    chirp: Env,
    glide: f32,
    knock: f32,
    hiss_lvl: f32,
    chirp_lvl: f32,
    /// No two strokes are quite the same.
    vary: f32,
    filt: [Svf; 2],
}

/// Envelopes and filter coefficients are updated every this many samples.
const CTRL: u32 = 16;

pub struct ColdHead {
    sr: f32,
    phase: f32,
    count: u32,
    noise: u32,
    strokes: [Stroke; 2],
    res: [Svf; 3],
    knock_phase: f32,
    hum_phase: f32,
    rumble: [Svf; 2],
    flow: [Svf; 2],
    hum_lvl: f32,
}

impl ColdHead {
    pub fn new(sr: f32) -> Self {
        let mut c = Self {
            sr,
            phase: 1.0,
            count: 0,
            noise: 0xBEEF_1234,
            strokes: [Stroke::default(); 2],
            res: [Svf::default(); 3],
            knock_phase: 0.0,
            hum_phase: 0.0,
            rumble: [Svf::default(); 2],
            flow: [Svf::default(); 2],
            hum_lvl: 0.0,
        };
        for r in &mut c.rumble {
            r.set(sr, 170.0, 0.7);
        }
        for f in &mut c.flow {
            f.set(sr, 500.0, 0.5);
        }
        c
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.sr);
    }

    /// Start a new cycle right now, so a note lands on the intake stroke.
    pub fn retrigger(&mut self) {
        self.phase = 1.0;
        self.count = 0;
    }

    #[inline]
    fn white(&mut self) -> f32 {
        self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.noise >> 9) as f32 / 4_194_304.0 - 1.0
    }

    fn open_valve(&mut self, which: usize) {
        let vary = 1.0 + 0.14 * self.white();
        let s = &mut self.strokes[which];
        s.vary = vary;
        s.age = 0;
        s.hiss.trigger(1.0);
        s.chirp.trigger(1.0);
        s.glide = 1.0;
        s.knock = 1.0;
        self.knock_phase = 0.0;
    }

    fn control(&mut self, c: &ColdCtl) {
        let dt = CTRL as f32 / self.sr;
        let before = self.phase;
        self.phase += dt / c.period.max(0.02);
        if self.phase >= 1.0 {
            self.phase -= self.phase.floor();
            self.open_valve(0);
        }
        // The exhaust valve opens a little before the half-way point.
        if before < 0.47 && self.phase >= 0.47 {
            self.open_valve(1);
        }

        let dec = |tau: f32| (-dt / tau.max(1e-3)).exp();
        // Short cycles squeeze everything.
        let squeeze = (c.period / 0.83).min(1.0);
        for (i, s) in self.strokes.iter_mut().enumerate() {
            let exhaust = i == 1;
            // The exhaust stroke is slower and duller.
            let (tau, rise, top) = if exhaust {
                (0.85 * c.tau, 0.055 * squeeze, 0.8)
            } else {
                (c.tau, 0.022 * squeeze, 1.0)
            };
            let e = s.hiss.step(dec(tau), dec(rise));
            s.hiss_lvl = 1.5 * e * s.vary * c.layers[i] * if exhaust { 1.8 * c.exhaust } else { 1.0 };
            // The hiss darkens as the pressure difference drops.
            let hz = c.bright_hz * top * (0.22 + 1.1 * e.clamp(0.0, 1.0));
            for f in &mut s.filt {
                f.set(self.sr, hz, 0.8);
            }

            // The chirp usually comes twice in quick succession.
            s.age += 1;
            if s.age == (0.065 * squeeze / dt) as u32 {
                s.chirp.trigger(0.42);
            }
            let ce = s.chirp.step(dec(0.040 * squeeze), dec(0.007));
            s.chirp_lvl = ce * (2.0 - s.vary) * c.layers[2] * if exhaust { 0.55 * c.exhaust } else { 1.0 };
            s.glide *= dec(0.035 * squeeze);
            s.knock *= dec(0.05);
        }

        // The whistle follows whichever valve opened last.
        let last = if self.strokes[1].age < self.strokes[0].age { 1 } else { 0 };
        let s = &self.strokes[last];
        let hz = c.chirp_hz * (1.0 + 0.6 * s.glide) * if last == 1 { 0.92 } else { 1.0 };
        for (r, (ratio, q)) in self.res.iter_mut().zip([(1.0, 7.0), (1.5, 6.0), (2.35, 5.0)]) {
            r.set(self.sr, hz * ratio, q);
        }
        self.hum_lvl = c.layers[4];
    }

    #[inline]
    pub fn tick(&mut self, c: &ColdCtl) -> (f32, f32) {
        if self.count == 0 {
            self.control(c);
        }
        self.count = (self.count + 1) % CTRL;

        let (n1, n2, n3) = (self.white(), self.white(), self.white());
        let nr = n1 * (1.0 - c.width) + n2 * c.width;

        // Hiss
        let (mut l, mut r) = (0.0, 0.0);
        let mut chirp_in = 0.0;
        let mut knock = 0.0;
        for s in &mut self.strokes {
            if s.hiss_lvl.abs() > 1e-5 {
                l += s.filt[0].tick(n1).1 * s.hiss_lvl;
                r += s.filt[1].tick(nr).1 * s.hiss_lvl;
            }
            chirp_in += s.chirp_lvl;
            knock += s.knock;
        }

        // Chirp: turbulence whistling through the valve.
        let x = n3 * chirp_in;
        let chirp = self.res[0].tick(x).1 + 0.45 * self.res[1].tick(x).1 + 0.2 * self.res[2].tick(x).1;

        // Knock of the displacer.
        self.knock_phase += 74.0 / self.sr;
        if self.knock_phase >= 1.0 {
            self.knock_phase -= 1.0;
        }
        let knock = 0.25 * knock * c.layers[3] * (std::f32::consts::TAU * self.knock_phase).sin();

        // Compressor: mains hum (the valve motor is synchronous, so the hum follows the cycle
        // rate: 60 Hz for 1.2 cycles per second) and rumble.
        let hum_hz = (50.0 / c.period.max(0.02)).clamp(30.0, 120.0);
        self.hum_phase += hum_hz / self.sr;
        if self.hum_phase >= 1.0 {
            self.hum_phase -= 1.0;
        }
        let w = std::f32::consts::TAU * self.hum_phase;
        let hum = 0.11 * w.sin() + 0.08 * (2.0 * w + 0.7).sin() + 0.04 * (3.0 * w + 1.9).sin();
        // Rumble, and the helium that keeps flowing between the strokes.
        let rum_l = 4.5 * self.rumble[0].tick(n2).0 + 0.9 * self.flow[0].tick(n2).1;
        let rum_r = 4.5 * self.rumble[1].tick(n3).0 + 0.9 * self.flow[1].tick(n3).1;
        let bed_l = self.hum_lvl * (hum + rum_l);
        let bed_r = self.hum_lvl * (hum + rum_l * (1.0 - c.width) + rum_r * c.width);

        let mid = 2.2 * chirp + knock;
        (soft(0.3 * (1.6 * l + mid + bed_l)), soft(0.3 * (1.6 * r + mid + bed_r)))
    }
}
