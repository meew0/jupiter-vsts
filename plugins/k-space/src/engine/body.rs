//! The scanner as a sounding body.
//!
//! A gradient coil sits in the static field B0. Every change of its current is a change of
//! Lorentz force on the conductors, and the coil former, cryostat and covers ring with it. The
//! acoustic transfer function from gradient current to sound pressure is, to a good
//! approximation, linear and dominated by a few dozen structural resonances between roughly
//! 100 Hz and 3 kHz, and it is different for the X, Y and Z coils.
//!
//! Each coil is modelled as a parallel bank of resonators, driven by a blend of the slew rate
//! (which is what makes the bright, pitched buzz) and the gradient amplitude itself (the low
//! thump of big lobes). Left and right ears get slightly different banks.
//!
//! The static field does three things here. The force, and with it the level, is proportional
//! to B0. The structure is conductive and moves in that field, so it is also braked by the eddy
//! currents its own motion induces: this Lorentz damping grows with B0 squared, and it is why
//! the resonances of a low field magnet ring long and narrow while those of a 7 T magnet are
//! broad and short, and why the level at a resonance grows more slowly with the field than the
//! level between resonances. And the harder the walls are driven, the sooner the panels
//! saturate and whatever is loose on them starts to rattle.

pub const N_MODES: usize = 16;
pub const N_BORES: usize = 5;

pub const BORE_NAMES: [&str; N_BORES] = [
    "Closed 60 cm",
    "Wide 70 cm",
    "Short bore",
    "Head-only UHF",
    "Open low-field",
];

/// (frequency in Hz, gain, Q)
type Mode = (f32, f32, f32);

struct Bore {
    /// The transverse (X) coil. Y is the same winding rotated by 90 degrees: it sees the same
    /// kind of structure, but the patient table and supports break the symmetry.
    xy: [Mode; 13],
    z: [Mode; 11],
    y_shift: f32,
}

static BORES: [Bore; N_BORES] = [
    // A compact, stiff whole body magnet: most of the energy sits between 600 Hz and 2 kHz.
    Bore {
        xy: [
            (95.0, 0.30, 7.0),
            (212.0, 0.30, 9.0),
            (430.0, 0.40, 13.0),
            (568.0, 0.75, 17.0),
            (756.0, 1.00, 21.0),
            (1008.0, 0.90, 24.0),
            (1150.0, 0.70, 24.0),
            (1386.0, 0.60, 27.0),
            (1518.0, 0.95, 28.0),
            (1772.0, 0.55, 28.0),
            (2046.0, 0.60, 30.0),
            (2700.0, 0.30, 28.0),
            (3500.0, 0.18, 24.0),
        ],
        z: [
            (120.0, 0.35, 7.0),
            (340.0, 0.40, 11.0),
            (630.0, 0.80, 17.0),
            (875.0, 0.70, 19.0),
            (1120.0, 1.00, 24.0),
            (1290.0, 0.80, 25.0),
            (1480.0, 0.70, 27.0),
            (1850.0, 0.60, 28.0),
            (2400.0, 0.40, 28.0),
            (3100.0, 0.25, 26.0),
            (4000.0, 0.12, 22.0),
        ],
        y_shift: 1.062,
    },
    // A wide bore: a larger, thinner shell with lower and denser resonances.
    Bore {
        xy: [
            (72.0, 0.45, 6.0),
            (124.0, 0.70, 8.0),
            (292.0, 0.80, 11.0),
            (373.0, 1.20, 15.0),
            (497.0, 0.80, 16.0),
            (620.0, 0.85, 18.0),
            (767.0, 0.60, 19.0),
            (1118.0, 0.90, 22.0),
            (1367.0, 0.50, 23.0),
            (1739.0, 0.50, 25.0),
            (2070.0, 0.70, 26.0),
            (2361.0, 0.40, 26.0),
            (3200.0, 0.18, 22.0),
        ],
        z: [
            (88.0, 0.50, 6.0),
            (183.0, 0.80, 9.0),
            (269.0, 0.80, 11.0),
            (454.0, 1.10, 15.0),
            (634.0, 0.80, 17.0),
            (842.0, 0.60, 19.0),
            (1086.0, 1.00, 22.0),
            (1532.0, 0.50, 24.0),
            (2199.0, 0.50, 25.0),
            (2800.0, 0.25, 24.0),
            (3700.0, 0.12, 20.0),
        ],
        y_shift: 1.045,
    },
    // A short magnet with heavy covers: a strong low-mid body and a tonal peak around 1 kHz.
    Bore {
        xy: [
            (101.0, 0.45, 9.0),
            (180.0, 0.50, 10.0),
            (335.0, 0.80, 14.0),
            (541.0, 0.90, 17.0),
            (721.0, 0.60, 18.0),
            (1000.0, 1.00, 24.0),
            (1141.0, 0.80, 24.0),
            (1300.0, 0.45, 24.0),
            (1569.0, 0.50, 26.0),
            (1700.0, 0.40, 26.0),
            (2023.0, 0.55, 27.0),
            (2370.0, 0.50, 27.0),
            (3000.0, 0.15, 22.0),
        ],
        z: [
            (135.0, 0.50, 8.0),
            (261.0, 0.50, 11.0),
            (396.0, 0.70, 14.0),
            (595.0, 0.80, 17.0),
            (793.0, 0.90, 19.0),
            (923.0, 0.80, 21.0),
            (1051.0, 0.90, 23.0),
            (1386.0, 0.60, 25.0),
            (1785.0, 0.45, 26.0),
            (2229.0, 0.45, 26.0),
            (2900.0, 0.15, 22.0),
        ],
        y_shift: 1.071,
    },
    // A small, very stiff head gradient insert at ultra-high field: high, sharp, metallic.
    Bore {
        xy: [
            (160.0, 0.20, 8.0),
            (480.0, 0.45, 16.0),
            (910.0, 0.80, 26.0),
            (1290.0, 1.00, 32.0),
            (1560.0, 0.60, 34.0),
            (1750.0, 0.90, 36.0),
            (2200.0, 0.80, 38.0),
            (2650.0, 0.70, 38.0),
            (3300.0, 0.60, 38.0),
            (4100.0, 0.45, 36.0),
            (5200.0, 0.30, 32.0),
            (6400.0, 0.18, 28.0),
            (7900.0, 0.10, 24.0),
        ],
        z: [
            (210.0, 0.20, 8.0),
            (620.0, 0.50, 18.0),
            (1080.0, 0.90, 28.0),
            (1430.0, 1.00, 34.0),
            (1980.0, 0.85, 36.0),
            (2480.0, 0.70, 38.0),
            (3050.0, 0.60, 38.0),
            (3800.0, 0.50, 36.0),
            (4700.0, 0.35, 34.0),
            (5900.0, 0.20, 30.0),
            (7200.0, 0.10, 26.0),
        ],
        y_shift: 1.083,
    },
    // An open, low-field magnet: big flat plates, low and heavily damped. More knock than buzz.
    Bore {
        xy: [
            (48.0, 0.60, 4.0),
            (82.0, 0.80, 5.0),
            (118.0, 0.90, 6.0),
            (171.0, 1.00, 7.0),
            (262.0, 0.90, 8.0),
            (388.0, 0.80, 9.0),
            (520.0, 0.70, 10.0),
            (702.0, 0.55, 11.0),
            (955.0, 0.40, 12.0),
            (1310.0, 0.28, 12.0),
            (1800.0, 0.16, 12.0),
            (2500.0, 0.08, 10.0),
            (3400.0, 0.04, 9.0),
        ],
        z: [
            (60.0, 0.70, 4.0),
            (104.0, 0.90, 5.0),
            (150.0, 1.00, 6.0),
            (231.0, 0.90, 7.0),
            (330.0, 0.85, 8.0),
            (467.0, 0.70, 9.0),
            (640.0, 0.60, 10.0),
            (890.0, 0.40, 11.0),
            (1220.0, 0.28, 12.0),
            (1700.0, 0.15, 12.0),
            (2400.0, 0.07, 10.0),
        ],
        y_shift: 1.12,
    },
];

/// A parallel bank of band-pass resonators, laid out so the loop vectorizes.
#[derive(Clone, Copy)]
struct Bank {
    b0: [f32; N_MODES],
    a1: [f32; N_MODES],
    a2: [f32; N_MODES],
    /// How much of the low "thump" input each mode takes instead of the slew input.
    lf: [f32; N_MODES],
    s1: [f32; N_MODES],
    s2: [f32; N_MODES],
}

impl Bank {
    const ZERO: Bank = Bank {
        b0: [0.0; N_MODES],
        a1: [0.0; N_MODES],
        a2: [0.0; N_MODES],
        lf: [0.0; N_MODES],
        s1: [0.0; N_MODES],
        s2: [0.0; N_MODES],
    };

    #[inline]
    fn tick(&mut self, slew: f32, amp: f32) -> f32 {
        let mut sum = 0.0;
        for i in 0..N_MODES {
            let x = slew + self.lf[i] * amp;
            let bx = self.b0[i] * x;
            let y = bx + self.s1[i];
            self.s1[i] = self.s2[i] - self.a1[i] * y;
            self.s2[i] = -bx - self.a2[i] * y;
            sum += y;
        }
        sum
    }

    fn set(&mut self, i: usize, sr: f32, f: f32, gain: f32, q: f32) {
        let f = f.min(0.45 * sr);
        let w = std::f32::consts::TAU * f / sr;
        let alpha = w.sin() / (2.0 * q.max(0.5));
        let a0 = 1.0 + alpha;
        // Fade out modes that run into Nyquist instead of letting them pile up there.
        let fade = ((0.45 * sr - f) / (0.05 * sr)).clamp(0.0, 1.0);
        // The covers and the air take the edge off: the measured spectra fall off quickly
        // above 2 kHz.
        let tilt = 1.0 / (1.0 + (f / 1500.0) * (f / 1500.0));
        self.b0[i] = gain * tilt * fade * alpha / a0;
        self.a1[i] = -2.0 * w.cos() / a0;
        self.a2[i] = (1.0 - alpha) / a0;
        // Low modes follow the gradient amplitude: that's the thump of diffusion lobes.
        self.lf[i] = if f < 260.0 { 0.3 * (1.0 - f / 260.0) + 0.06 } else { 0.0 };
    }

    fn clear(&mut self) {
        self.s1 = [0.0; N_MODES];
        self.s2 = [0.0; N_MODES];
    }
}

fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 32768.0 - 1.0
}

#[derive(Clone, Copy, PartialEq)]
pub struct BodyParams {
    pub bore: usize,
    /// Scales all resonances: 1.0 is life size, larger is a bigger, lower body.
    pub size: f32,
    /// 0..1, 0.5 is neutral.
    pub damping: f32,
    pub width: f32,
    /// Tesla, for the Lorentz damping.
    pub field: f32,
}

/// What the eddy currents do to a mode at `f` Hz in a field of `field` tesla: the factor on its
/// Q, and on its level at resonance per unit of force, relative to 3 T, where the mode tables
/// were set. The braking force is proportional to velocity and to B0 squared, which adds the
/// same bandwidth in hertz to every mode, so the low ones lose the most.
pub fn lorentz_damping(f: f32, field: f32) -> f32 {
    let k = 0.5 * (800.0 / f.max(20.0)).sqrt().clamp(0.4, 2.5);
    let b = field.max(0.0) / 3.0;
    (1.0 + k) / (1.0 + k * b * b)
}

pub struct Body {
    sr: f32,
    /// [channel][coil]
    banks: [[Bank; 3]; 2],
    prev: [f32; 3],
    current: Option<BodyParams>,
    slew_scale: f32,
    prev_x: [f32; 2],
    rat_hp: [f32; 2],
    rat_k: f32,
    /// [channel][part]
    parts: [[Part; N_PARTS]; 2],
    /// Sample period relative to 48 kHz: the parts fly in those units.
    dt: f32,
}

pub const N_PARTS: usize = 3;

/// (hold-down relative to the control, play between its two stops, restitution, two modes of
/// what it hits as (Hz, Q, gain))
type PartSpec = (f32, f32, f32, [(f32, f32, f32); 2]);

/// The loose parts: a cover panel that buzzes, a cable tray that clatters, something small and
/// hard that ticks.
static PARTS: [PartSpec; N_PARTS] = [
    (1.0, 3.0, 0.35, [(640.0, 9.0, 1.0), (1730.0, 12.0, 0.7)]),
    (0.45, 9.0, 0.5, [(480.0, 6.0, 1.0), (1350.0, 9.0, 0.7)]),
    (2.2, 1.2, 0.2, [(2650.0, 14.0, 0.8), (4300.0, 16.0, 0.6)]),
];

/// Something loose lying against the wall, with a little play before it meets a second stop. The
/// wall shakes it; while the wall's acceleration stays below what holds the part down it rides
/// along silently, above that it lifts off, flies and comes down again at its own pace, which
/// is what makes a rattle so unlike the vibration that causes it: subharmonics, chatter, and
/// from one bounce to the next no two alike. Every landing rings the two things that meet.
#[derive(Clone, Copy, Default)]
struct Part {
    /// Distance from the wall, and its rate of change.
    u: f32,
    v: f32,
    hold: f32,
    play: f32,
    rest: f32,
    /// Two-pole resonators: coefficients and states.
    c1: [f32; 2],
    c2: [f32; 2],
    gain: [f32; 2],
    y1: [f32; 2],
    y2: [f32; 2],
}

impl Part {
    fn new(spec: &PartSpec, sr: f32, detune: f32) -> Self {
        let mut p = Part { hold: spec.0, play: spec.1, rest: spec.2, ..Default::default() };
        for (k, &(f, q, gain)) in spec.3.iter().enumerate() {
            let w = std::f32::consts::TAU * (f * detune).min(0.42 * sr) / sr;
            let r = (-w / (2.0 * q)).exp();
            p.c1[k] = 2.0 * r * w.cos();
            p.c2[k] = -r * r;
            p.gain[k] = gain * w.sin();
        }
        p
    }

    fn clear(&mut self) {
        self.u = 0.0;
        self.v = 0.0;
        self.y1 = [0.0; 2];
        self.y2 = [0.0; 2];
    }

    /// `accel`: the wall's acceleration, `hold`: what presses the part against it, both per
    /// 48 kHz sample squared. Returns the sound of this sample's landing, if any, and the ringing.
    #[inline]
    fn tick(&mut self, accel: f32, hold: f32, dt: f32) -> f32 {
        let mut hit = 0.0;
        if self.u > 0.0 || self.v != 0.0 || accel > hold * self.hold {
            self.v -= (hold * self.hold + accel) * dt;
            self.u += self.v * dt;
            if self.u <= 0.0 {
                // Back on the wall. A landing too slow to hear is the end of the flight.
                hit = -self.v;
                self.u = 0.0;
                self.v = if hit > 0.004 { hit * self.rest } else { 0.0 };
            } else if self.u >= self.play {
                // The far stop: softer, and it sends the part back.
                hit = 0.6 * self.v;
                self.u = self.play;
                self.v = -self.v * self.rest;
            }
        }
        let mut out = 0.15 * hit;
        for k in 0..2 {
            let y = self.c1[k] * self.y1[k] + self.c2[k] * self.y2[k] + self.gain[k] * hit + 1e-20;
            self.y2[k] = self.y1[k];
            self.y1[k] = y;
            out += y;
        }
        out
    }
}

impl Body {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            banks: [[Bank::ZERO; 3]; 2],
            prev: [0.0; 3],
            current: None,
            slew_scale: sr * 2.0e-4,
            prev_x: [0.0; 2],
            rat_hp: [0.0; 2],
            rat_k: 1.0 - (-std::f32::consts::TAU * 350.0 / sr).exp(),
            // The parts on the two sides are not the same parts.
            parts: [PARTS.each_ref().map(|p| Part::new(p, sr, 1.0)), {
                let mut k = 0;
                PARTS.each_ref().map(|p| {
                    k += 1;
                    let mut part = Part::new(p, sr, 1.0 + 0.07 * hash(900 + k));
                    part.hold *= 1.0 + 0.3 * hash(950 + k);
                    part.play *= 1.0 + 0.3 * hash(970 + k);
                    part
                })
            }],
            dt: 48000.0 / sr,
        }
    }

    pub fn reset(&mut self) {
        for ch in &mut self.banks {
            for b in ch {
                b.clear();
            }
        }
        self.prev = [0.0; 3];
        self.prev_x = [0.0; 2];
        self.rat_hp = [0.0; 2];
        for ch in &mut self.parts {
            for p in ch {
                p.clear();
            }
        }
    }

    /// Recomputes the resonators if anything changed.
    pub fn configure(&mut self, p: BodyParams) {
        if self.current == Some(p) {
            return;
        }
        self.current = Some(p);
        let bore = &BORES[p.bore.min(N_BORES - 1)];
        let fscale = 1.0 / p.size.max(0.1);
        let qscale = 8.0_f32.powf(0.5 - p.damping);
        for ch in 0..2 {
            for coil in 0..3 {
                let bank = &mut self.banks[ch][coil];
                let (modes, shift): (&[Mode], f32) = match coil {
                    0 => (&bore.xy, 1.0),
                    1 => (&bore.xy, bore.y_shift),
                    _ => (&bore.z, 1.0),
                };
                for i in 0..N_MODES {
                    if i >= modes.len() {
                        bank.b0[i] = 0.0;
                        continue;
                    }
                    let (f, g, q) = modes[i];
                    let id = (p.bore * 1000 + coil * 100 + i) as u32;
                    // The Y coil is not just a shifted X coil.
                    let (jf, jg) = if coil == 1 {
                        (1.0 + 0.03 * hash(id), 1.0 + 0.35 * hash(id + 7))
                    } else {
                        (1.0, 1.0)
                    };
                    // The two ears hear a slightly different mix of every mode.
                    let side = if ch == 0 { 1.0 } else { -1.0 };
                    let df = 1.0 + side * p.width * 0.012 * hash(id + 31);
                    let dg = 1.0 + side * p.width * 0.45 * hash(id + 53);
                    let f = f * shift * jf * fscale * df;
                    let ld = lorentz_damping(f, p.field);
                    // A band-pass of constant peak gain: scaling gain and Q together leaves
                    // the response between the resonances alone, as the physics does.
                    // The damping control does the same from the other side: a resonance that is
                    // damped more is lower as well as broader. (Scaling Q alone left the peaks
                    // where they were and let more through between them, so that more damping
                    // was louder.)
                    bank.set(i, self.sr, f, g * jg * dg * ld * qscale, q * qscale * ld);
                }
            }
        }
    }

    /// Takes the three coil currents, returns the stereo sound of the structure.
    ///
    /// `drive` is how hard the walls are shaken (the force: field times current), in units where
    /// the panels start to saturate around 1 and give no more beyond 2. `rattle` is how loose the loose parts are.
    #[inline]
    pub fn tick(&mut self, g: [f32; 3], drive: f32, rattle: f32) -> (f32, f32) {
        let mut out = [0.0f32; 2];
        for coil in 0..3 {
            let slew = (g[coil] - self.prev[coil]) * self.slew_scale;
            self.prev[coil] = g[coil];
            // A little of the slew goes out directly: the dry click of every ramp.
            let direct = 0.015 * slew;
            out[0] += self.banks[0][coil].tick(slew, g[coil]) + direct;
            out[1] += self.banks[1][coil].tick(slew, g[coil]) + direct;
        }

        // The level follows the force only by its square root: a field strength control that
        // is mostly a volume control is of little use on an instrument.
        let norm = LEVEL / drive.max(0.02).sqrt();
        // Tight parts need the walls of a 7 T magnet to lift off, loose ones go at any field.
        let hold = 0.3 * (1.0 - rattle).powi(3) + 0.004;
        let mut res = [0.0f32; 2];
        for ch in 0..2 {
            let x = out[ch] * drive;
            // Panels saturate a little asymmetrically.
            let mut y = 2.0 * soft(0.5 * (x + 0.08 * x * x.abs()));
            if rattle > 0.0 {
                let accel = (x - self.prev_x[ch]) / self.dt;
                let mut sum = 0.0;
                for part in &mut self.parts[ch] {
                    sum += part.tick(accel, hold, self.dt);
                }
                // What comes off a small part has no low end.
                self.rat_hp[ch] += self.rat_k * (sum - self.rat_hp[ch]);
                y += RATTLE * rattle.sqrt() * soft(sum - self.rat_hp[ch]);
            }
            self.prev_x[ch] = x;
            res[ch] = y * norm;
        }
        (res[0], res[1])
    }
}

/// Sets the small-signal gain of the body so that it is what it was before `drive` was given
/// its physical scale (0.8 at 3 T and 70 % gradient amplitude).
const LEVEL: f32 = 0.8 / 1.79;
/// Level of the rattle against the walls.
const RATTLE: f32 = 0.35;

/// A cheap tanh.
#[inline]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}
