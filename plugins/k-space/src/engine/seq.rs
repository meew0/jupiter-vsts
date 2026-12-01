//! Pulse sequence generators.
//!
//! Every sequence is a small state machine that emits gradient lobes (trapezoids, or a spiral
//! chirp) block by block: one block is typically one TR of a gradient echo sequence, one echo
//! spacing of a spin echo train, one pair of EPI readout lines, or a preparation module.
//!
//! All sequences share the same macro structure, which is what makes them playable:
//!
//! * a **fast period** `tf` (TR for gradient echo, echo spacing for TSE, readout period for
//!   EPI). This is what you hear as the pitch.
//! * a **shot period** `ts` (the slice/shot/TR interval). This is what you hear as the rhythm.
//! * a **train**: the fraction of the shot that is filled with fast kernels.
//!
//! Lobes are emitted on logical axes (readout, phase, slice) and mapped to the physical
//! gradient coils (X, Y, Z) through the slice orientation matrix.

pub const R: usize = 0;
pub const P: usize = 1;
pub const S: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Layer {
    Slice = 0,
    Phase = 1,
    Read = 2,
    Spoil = 3,
    Prep = 4,
}
pub const N_LAYERS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Seq {
    Prescan = 0,
    Localizer,
    #[default]
    Gre,
    Ssfp,
    Mprage,
    Dixon,
    Tse,
    Stir,
    Flair,
    Haste,
    Tse3d,
    Propeller,
    Epi,
    Dwi,
    Spiral,
    /// Not a pulse sequence: the cryocooler, see `coldhead.rs`.
    ColdHead,
}
pub const N_SEQ: usize = 16;

impl Seq {
    pub const ALL: [Seq; N_SEQ] = [
        Seq::Prescan,
        Seq::Localizer,
        Seq::Gre,
        Seq::Ssfp,
        Seq::Mprage,
        Seq::Dixon,
        Seq::Tse,
        Seq::Stir,
        Seq::Flair,
        Seq::Haste,
        Seq::Tse3d,
        Seq::Propeller,
        Seq::Epi,
        Seq::Dwi,
        Seq::Spiral,
        Seq::ColdHead,
    ];

    pub fn from_index(i: usize) -> Seq {
        Self::ALL[i.min(N_SEQ - 1)]
    }

    pub fn info(self) -> &'static SeqInfo {
        &INFO[self as usize]
    }

    /// Protocol default for the fast period in seconds. A few sequences depend on B0.
    pub fn tf_default(self, field: f32) -> f64 {
        match self {
            // Dual echo Dixon wants its echoes at the fat/water opposed- and in-phase times,
            // which are inversely proportional to the field strength.
            Seq::Dixon => (1.5 + 4.2 * (1.5 / field.max(0.2)) as f64).clamp(2.2, 14.0) * 1e-3,
            _ => self.info().tf_ms * 1e-3,
        }
    }
}

pub struct SeqInfo {
    pub name: &'static str,
    pub short: &'static str,
    /// What the vendors call it.
    pub aka: &'static str,
    /// What the fast period physically is.
    pub pitch_is: &'static str,
    pub tf_ms: f64,
    pub ts_s: f64,
    /// Default train fill fraction.
    pub train: f32,
    /// Nominal scan duration in seconds, used for the scan position.
    pub scan_s: f64,
    /// Loudness trim so that switching sequences doesn't jump in level.
    pub gain: f32,
    /// What the layers do in this sequence: slice, phase, read, spoil, prep.
    pub layers: [&'static str; N_LAYERS],
}

const NA: &str = "";

pub static INFO: [SeqInfo; N_SEQ] = [
    SeqInfo {
        name: "Prescan",
        short: "PRESCAN",
        aka: "Auto prescan, frequency / transmit gain calibration",
        pitch_is: "pulse spacing",
        tf_ms: 3.0,
        ts_s: 1.0,
        train: 0.02,
        scan_s: 20.0,
        gain: 1.6,
        layers: ["Voxel selection", NA, "Readout", "Crushers", NA],
    },
    SeqInfo {
        name: "Localizer",
        short: "LOCALIZER",
        aka: "3-plane scout: short bursts of fast gradient echo, cycling through the planes",
        pitch_is: "TR",
        tf_ms: 7.0,
        ts_s: 1.4,
        train: 0.4,
        scan_s: 4.2 * 6.0,
        gain: 1.0,
        layers: ["Slice select", "Phase encode", "Readout", "Spoilers", NA],
    },
    SeqInfo {
        name: "Gradient Echo",
        short: "GRE",
        aka: "Basic spoiled GRE: FLASH, SPGR, T1-FFE",
        pitch_is: "TR",
        tf_ms: 8.06,
        ts_s: 0.5,
        train: 1.0,
        scan_s: 80.0,
        gain: 1.1,
        layers: ["Slice select", "Phase encode", "Readout", "Spoilers", NA],
    },
    SeqInfo {
        name: "Balanced SSFP",
        short: "bSSFP",
        aka: "TrueFISP, FIESTA, balanced FFE. Shorten the train for gated cine bursts",
        pitch_is: "TR",
        tf_ms: 4.2,
        ts_s: 1.0,
        train: 1.0,
        scan_s: 30.0,
        gain: 1.3,
        layers: ["Slice select", "Phase encode", "Readout", NA, NA],
    },
    SeqInfo {
        name: "MP-RAGE",
        short: "MP-RAGE",
        aka: "Inversion prepared 3D gradient echo: MPRAGE, BRAVO, 3D TFE",
        pitch_is: "echo spacing",
        tf_ms: 7.4,
        ts_s: 2.0,
        train: 0.8,
        scan_s: 240.0,
        gain: 0.9,
        layers: ["Partition encode", "Phase encode", "Readout", "Spoilers", "Inversion spoiler"],
    },
    SeqInfo {
        name: "3D Dixon",
        short: "DIXON",
        aka: "Dual echo 3D gradient echo: VIBE, LAVA-Flex, mDixon", // Pitch follows the field
        pitch_is: "TR",
        tf_ms: 4.1,
        ts_s: 0.25,
        train: 1.0,
        scan_s: 18.0,
        gain: 0.52,
        layers: ["Partition encode", "Phase encode", "Bipolar readout", "Spoilers", "Fat sat spoiler"],
    },
    SeqInfo {
        name: "Turbo Spin Echo",
        short: "TSE",
        aka: "TSE, FSE, FRFSE: one echo train per slice",
        pitch_is: "echo spacing",
        tf_ms: 10.9,
        ts_s: 0.2,
        train: 0.75,
        scan_s: 120.0,
        gain: 2.4,
        layers: ["Slice select", "Phase encode", "Readout", "Crushers", NA],
    },
    SeqInfo {
        name: "STIR",
        short: "STIR",
        aka: "Short TI inversion recovery TSE: inversion followed by an echo burst",
        pitch_is: "echo spacing",
        tf_ms: 9.0,
        ts_s: 0.3,
        train: 0.5,
        scan_s: 180.0,
        gain: 2.0,
        layers: ["Slice select", "Phase encode", "Readout", "Crushers", "Inversion"],
    },
    SeqInfo {
        name: "FLAIR",
        short: "FLAIR",
        aka: "Long TI inversion recovery TSE: a run of inversions, a pause, a run of echo trains",
        pitch_is: "echo spacing",
        tf_ms: 9.5,
        ts_s: 7.0,
        train: 0.85,
        scan_s: 240.0,
        gain: 1.8,
        layers: ["Slice select", "Phase encode", "Readout", "Crushers", "Inversion"],
    },
    SeqInfo {
        name: "Single-shot TSE",
        short: "HASTE",
        aka: "HASTE, SSFSE, single-shot TSE: one long half-Fourier echo train per slice",
        pitch_is: "echo spacing",
        tf_ms: 4.6,
        ts_s: 1.2,
        train: 0.55,
        scan_s: 40.0,
        gain: 1.9,
        layers: ["Slice select", "Phase encode", "Readout", "Crushers", NA],
    },
    SeqInfo {
        name: "3D TSE",
        short: "3D TSE",
        aka: "SPACE, CUBE, VISTA: very long non-selective echo trains",
        pitch_is: "echo spacing",
        tf_ms: 3.8,
        ts_s: 1.33,
        train: 0.35,
        scan_s: 300.0,
        gain: 0.7,
        layers: ["Partition encode", "Phase encode", "Readout", "Crushers", NA],
    },
    SeqInfo {
        name: "PROPELLER",
        short: "PROPELLER",
        aka: "PROPELLER, BLADE, MultiVane: TSE blades rotating in-plane from shot to shot",
        pitch_is: "echo spacing",
        tf_ms: 6.5,
        ts_s: 0.25,
        train: 0.8,
        scan_s: 4.0 * 16.0,
        gain: 1.4,
        layers: ["Slice select", "Phase encode", "Readout", "Crushers", NA],
    },
    SeqInfo {
        name: "EPI",
        short: "EPI",
        aka: "Gradient echo EPI: fMRI / BOLD, perfusion",
        pitch_is: "readout period (two lines)",
        tf_ms: 2.2,
        ts_s: 0.085,
        train: 0.65,
        scan_s: 2.0 * 16.0,
        gain: 1.6,
        layers: ["Slice select", "Blips", "EPI readout", "Fat sat / spoilers", NA],
    },
    SeqInfo {
        name: "Diffusion EPI",
        short: "DWI",
        aka: "Spin echo EPI with diffusion lobes. Scan position determines the direction",
        pitch_is: "readout period (two lines)",
        tf_ms: 2.0,
        ts_s: 0.17,
        train: 0.7,
        scan_s: 3.0 * 16.0,
        gain: 1.45,
        layers: ["Slice select", "Blips", "EPI readout", "Fat sat / crushers", "Diffusion lobes"],
    },
    SeqInfo {
        name: "Spiral",
        short: "SPIRAL",
        aka: "Spiral-out readout: two coils are driven in quadrature, rotated every interleaf",
        pitch_is: "spiral start frequency",
        tf_ms: 1.0,
        ts_s: 0.05,
        train: 0.5,
        scan_s: 24.0,
        gain: 1.75,
        layers: ["Slice select", NA, "Spiral readout", "Spoilers", NA],
    },
    SeqInfo {
        name: "Cold Head",
        short: "COLD HEAD",
        aka: "The helium cryocooler on its own: valve hiss, chirp and compressor hum. Not a sequence, it bypasses the coils",
        pitch_is: "chirp period",
        tf_ms: 5.0,
        ts_s: 1.0 / 1.2,
        train: 0.3,
        scan_s: 60.0,
        gain: 0.75,
        layers: ["Intake hiss", "Exhaust hiss", "Chirp", "Knock", "Hum"],
    },
];

// ---------------------------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Trap,
    Spiral,
}

/// A single gradient lobe, in sample units, already projected onto the physical coils.
#[derive(Clone, Copy)]
pub struct Event {
    pub t0: f64,
    pub dur: f32,
    pub ramp: f32,
    pub amp: f32,
    pub dir: [f32; 3],
    pub dir2: [f32; 3],
    pub layer: u8,
    pub kind: Kind,
    /// Spiral: start frequency in radians per sample, and the chirp time constant in samples.
    pub w0: f32,
    pub tau: f32,
    /// Running integral for the box-filtered trapezoid.
    pub f_prev: f32,
}

impl Event {
    const NONE: Event = Event {
        t0: 0.0,
        dur: 0.0,
        ramp: 1.0,
        amp: 0.0,
        dir: [0.0; 3],
        dir2: [0.0; 3],
        layer: 0,
        kind: Kind::Trap,
        w0: 0.0,
        tau: 1.0,
        f_prev: 0.0,
    };

    /// The integral of the trapezoid from its start up to `u` samples.
    #[inline]
    fn integral(&self, u: f32) -> f32 {
        let (r, d, a) = (self.ramp, self.dur, self.amp);
        if u <= 0.0 {
            0.0
        } else if u < r {
            a * u * u / (2.0 * r)
        } else if u <= d - r {
            a * (u - 0.5 * r)
        } else if u < d {
            let v = d - u;
            a * (d - r) - a * v * v / (2.0 * r)
        } else {
            a * (d - r)
        }
    }

    /// The value of this lobe averaged over the sample centered at `u` samples after its start.
    /// Averaging over the sample (a box filter) gives sub-sample accurate timing, which keeps
    /// the pitch exact, and it suppresses most of the aliasing of the corners.
    #[inline]
    pub fn eval(&mut self, u: f32) -> f32 {
        match self.kind {
            Kind::Trap => {
                let f = self.integral(u + 0.5);
                let v = f - self.f_prev;
                self.f_prev = f;
                v
            }
            Kind::Spiral => 0.0,
        }
    }

    /// Spiral lobes drive two directions in quadrature.
    #[inline]
    pub fn eval_spiral(&self, u: f32) -> (f32, f32) {
        if u < 0.0 || u > self.dur {
            return (0.0, 0.0);
        }
        let phase = self.w0 * 2.0 * self.tau * ((1.0 + u / self.tau).sqrt() - 1.0);
        let grow = (u / (0.25 * self.dur)).min(1.0).sqrt();
        let fade = ((self.dur - u) / self.ramp).min(1.0);
        let a = self.amp * grow * fade;
        let (s, c) = phase.sin_cos();
        (a * c, a * s)
    }
}

pub const MAX_EVENTS: usize = 64;

pub struct EventList {
    pub ev: [Event; MAX_EVENTS],
    pub len: usize,
}

impl Default for EventList {
    fn default() -> Self {
        Self { ev: [Event::NONE; MAX_EVENTS], len: 0 }
    }
}

impl EventList {
    #[inline]
    fn push(&mut self, e: Event) {
        if self.len < MAX_EVENTS {
            self.ev[self.len] = e;
            self.len += 1;
        }
    }
}

pub type Rot = [[f32; 3]; 3];

/// Collects the lobes of one block.
pub struct Emit<'a> {
    pub list: &'a mut EventList,
    /// Start of the block in samples.
    pub t_base: f64,
    pub sr: f64,
    /// Ramp time in samples for a full scale lobe (maximum gradient / slew rate).
    pub ramp_unit: f32,
    /// `rot[l]` is the physical direction of logical axis `l`.
    pub rot: Rot,
    pub cos: f32,
    pub sin: f32,
}

impl Emit<'_> {
    pub fn set_inplane(&mut self, angle: f32) {
        let (s, c) = angle.sin_cos();
        self.cos = c;
        self.sin = s;
    }

    fn dir(&self, axis: usize) -> [f32; 3] {
        let (r, p) = (self.rot[R], self.rot[P]);
        match axis {
            R => [0, 1, 2].map(|k| r[k] * self.cos + p[k] * self.sin),
            P => [0, 1, 2].map(|k| p[k] * self.cos - r[k] * self.sin),
            _ => self.rot[S],
        }
    }

    /// A trapezoid on a logical axis. `t` and `dur` are seconds relative to the block start.
    pub fn trap(&mut self, axis: usize, layer: Layer, t: f64, dur: f64, amp: f32) {
        let dir = self.dir(axis);
        self.trap_phys(dir, layer, t, dur, amp);
    }

    /// A trapezoid along an arbitrary physical direction.
    pub fn trap_phys(&mut self, dir: [f32; 3], layer: Layer, t: f64, dur: f64, amp: f32) {
        if amp.abs() < 1e-4 || dur <= 0.0 {
            return;
        }
        let dur_s = ((dur * self.sr) as f32).max(1.0);
        let mut amp = amp;
        let mut ramp = (amp.abs() * self.ramp_unit).max(0.25);
        // The gradient amplifier can't slew any faster: a lobe that is too short to reach its
        // amplitude becomes a smaller triangle.
        if ramp > 0.5 * dur_s {
            amp *= 0.5 * dur_s / ramp;
            ramp = 0.5 * dur_s;
        }
        self.list.push(Event {
            t0: self.t_base + t * self.sr,
            dur: dur_s,
            ramp,
            amp,
            dir,
            dir2: [0.0; 3],
            layer: layer as u8,
            kind: Kind::Trap,
            w0: 0.0,
            tau: 1.0,
            f_prev: 0.0,
        });
    }

    /// A spiral-out readout in the read/phase plane, starting at `f0` Hz and slowing down to a
    /// quarter of that.
    pub fn spiral(&mut self, t: f64, dur: f64, amp: f32, f0: f64, angle: f32) {
        let dur_s = ((dur * self.sr) as f32).max(4.0);
        let (s, c) = angle.sin_cos();
        let (r, p) = (self.dir(R), self.dir(P));
        self.list.push(Event {
            t0: self.t_base + t * self.sr,
            dur: dur_s,
            ramp: (self.ramp_unit * amp.abs()).clamp(4.0, 0.25 * dur_s),
            amp,
            dir: [0, 1, 2].map(|k| r[k] * c + p[k] * s),
            dir2: [0, 1, 2].map(|k| p[k] * c - r[k] * s),
            layer: Layer::Read as u8,
            kind: Kind::Spiral,
            w0: (std::f64::consts::TAU * f0 / self.sr) as f32,
            tau: dur_s / 15.0,
            f_prev: 0.0,
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Generators
// ---------------------------------------------------------------------------------------------

/// Everything a generator needs to know about the protocol, resolved by the voice.
pub struct Ctx {
    /// Fast period in seconds.
    pub tf: f64,
    /// Shot period in seconds.
    pub ts: f64,
    /// Fraction of the shot to fill with the train.
    pub frac: f32,
    pub bw: f32,
    pub prep: f32,
    /// Scan progress, 0..1.
    pub p: f32,
    /// Number of shots in a whole scan at the current shot period.
    pub shots: f32,
    pub plane: usize,
    pub rots: [Rot; 3],
    /// Stop after a single shot.
    pub one_shot: bool,
    /// Inversion recovery sequences: 0 the whole thing, 1 only the inversion, 2 only the
    /// readout.
    pub ir_part: u8,
    /// Number of slices per FLAIR pass.
    pub group: u32,
    /// How long the tissue takes to recover along the field, relative to 3 T. T1 grows with the
    /// field, and every inversion time is set by it.
    pub t1: f64,
}

#[derive(Default, Clone, Copy)]
pub struct SeqState {
    phase: u8,
    i: u32,
    j: u32,
    /// Number of fast kernels in the current train. Also read by the GUI.
    pub n: u32,
    t_used: f64,
    delta: f64,
    shot: u32,
    /// Completed shots.
    pub shots_done: u32,
}

#[inline]
fn lerp(a: f64, b: f64, x: f32) -> f64 {
    a + (b - a) * x as f64
}

impl SeqState {
    /// How many fast kernels fit in the shot after `t_prep` seconds of preparation.
    fn fit(&mut self, c: &Ctx, t_prep: f64, max: u32) {
        let room = (c.ts - t_prep).max(0.0) * c.frac as f64;
        self.n = ((room / c.tf) as u32).clamp(1, max);
    }

    fn begin(&mut self, c: &Ctx) {
        self.t_used = 0.0;
        self.i = 0;
        self.j = 0;
        self.shot = (c.p * c.shots) as u32;
    }

    fn used(&mut self, d: f64) -> Option<f64> {
        self.t_used += d;
        Some(d)
    }

    /// Wait for the next shot. Shots stay on a grid of the shot period, so that tempo synced
    /// rhythms don't drift when a train is longer than the period. A full train runs straight
    /// into the next shot, without a hiccup.
    fn gap(&mut self, c: &Ctx) -> Option<f64> {
        self.phase = 0;
        self.shots_done += 1;
        if c.one_shot {
            return Some(0.0);
        }
        if c.frac >= 0.999 {
            return None;
        }
        let k = (self.t_used / c.ts - 1e-6).ceil().max(1.0);
        let g = k * c.ts - self.t_used;
        (g > 1e-5).then_some(g)
    }
}

/// Emits the next block of `seq` and returns its duration in seconds.
pub fn next_block(seq: Seq, st: &mut SeqState, c: &Ctx, em: &mut Emit) -> f64 {
    em.rot = c.rots[c.plane];
    em.cos = 1.0;
    em.sin = 0.0;
    // A generator returns `None` when it only changed state and didn't consume any time.
    for _ in 0..8 {
        let d = match seq {
            Seq::Prescan => prescan(st, c, em),
            Seq::Localizer => localizer(st, c, em),
            Seq::Gre => gre(st, c, em),
            Seq::Ssfp => ssfp(st, c, em),
            Seq::Mprage => mprage(st, c, em),
            Seq::Dixon => dixon(st, c, em),
            Seq::Tse => tse(st, c, em, false),
            Seq::Propeller => tse(st, c, em, true),
            Seq::Stir => stir(st, c, em),
            Seq::Flair => flair(st, c, em),
            Seq::Haste => haste(st, c, em),
            Seq::Tse3d => tse3d(st, c, em),
            Seq::Epi => epi(st, c, em, false),
            Seq::Dwi => epi(st, c, em, true),
            Seq::Spiral => spiral(st, c, em),
            Seq::ColdHead => idle(st, c),
        };
        if let Some(d) = d {
            return d;
        }
    }
    c.tf
}

// --- Kernels --------------------------------------------------------------------------------

struct GreOpts {
    selective: bool,
    spoiled: bool,
    balanced: bool,
    bipolar: bool,
}

/// One TR of a gradient echo sequence.
fn gre_kernel(em: &mut Emit, c: &Ctx, tf: f64, ky: f32, kz: f32, o: GreOpts) {
    use Layer::*;
    let t = |x: f64| x * tf;
    if o.selective {
        em.trap(S, Slice, 0.0, t(0.18), 0.45);
        em.trap(S, Slice, t(0.18), t(0.10), -0.405);
    } else {
        // Non-selective 3D excitation: the slice axis encodes the partitions.
        em.trap(S, Slice, t(0.18), t(0.12), 0.6 * kz);
        em.trap(S, Slice, t(0.80), t(0.12), -0.6 * kz);
    }
    em.trap(P, Phase, t(0.18), t(0.12), 0.6 * ky);
    em.trap(P, Phase, t(0.80), t(0.12), -0.6 * ky);

    if o.bipolar {
        let rd = lerp(0.20, 0.12, c.bw);
        let a = (0.05 / rd).min(1.0) as f32;
        em.trap(R, Read, t(0.18), t(0.12), -a * (rd / 0.24) as f32);
        em.trap(R, Read, t(0.32), t(rd), a);
        em.trap(R, Read, t(0.34 + rd), t(rd), -a);
        em.trap(R, Spoil, t(0.80), t(0.15), 0.5);
    } else {
        let rd = lerp(0.42, 0.16, c.bw);
        let a = (0.085 / rd).min(1.0) as f32;
        let pre = -a * (rd / 0.24) as f32;
        em.trap(R, Read, t(0.18), t(0.12), pre);
        em.trap(R, Read, t(0.55 - 0.5 * rd), t(rd), a);
        if o.balanced {
            em.trap(R, Read, t(0.80), t(0.12), pre);
        } else if o.spoiled {
            em.trap(R, Spoil, t(0.80), t(0.15), 0.5);
        }
    }
    if o.balanced && o.selective {
        em.trap(S, Slice, t(0.89), t(0.10), -0.405);
    } else if o.spoiled {
        em.trap(S, Spoil, t(0.80), t(0.17), 0.8);
    }
}

/// Excitation in front of a spin echo train. Returns its duration: the first refocusing pulse
/// has to sit half an echo spacing after the excitation.
fn tse_excite(em: &mut Emit, c: &Ctx, selective: bool) -> f64 {
    use Layer::*;
    let e = c.tf;
    if selective {
        em.trap(S, Slice, 0.0, 0.20 * e, 0.45);
        em.trap(S, Slice, 0.20 * e, 0.10 * e, -0.45);
    }
    let rd = lerp(0.5, 0.2, c.bw);
    let a = (0.1 / rd).min(1.0) as f32;
    em.trap(R, Read, 0.20 * e, 0.22 * e, a * (rd / 0.44) as f32);
    0.45 * e
}

/// One echo spacing of a spin echo train: crusher, refocusing pulse, crusher, phase encode,
/// readout, rewinder.
fn tse_echo(em: &mut Emit, c: &Ctx, ky: f32, kz: Option<f32>) {
    use Layer::*;
    let e = c.tf;
    match kz {
        None => {
            em.trap(S, Spoil, 0.0, 0.08 * e, 0.8);
            em.trap(S, Slice, 0.08 * e, 0.14 * e, 0.4);
            em.trap(S, Spoil, 0.22 * e, 0.08 * e, 0.8);
        }
        Some(kz) => {
            em.trap(S, Spoil, 0.0, 0.09 * e, 0.5);
            em.trap(S, Spoil, 0.20 * e, 0.09 * e, 0.5);
            em.trap(S, Slice, 0.30 * e, 0.10 * e, 0.6 * kz);
            em.trap(S, Slice, 0.86 * e, 0.10 * e, -0.6 * kz);
        }
    }
    em.trap(P, Phase, 0.30 * e, 0.10 * e, 0.6 * ky);
    em.trap(P, Phase, 0.86 * e, 0.10 * e, -0.6 * ky);
    let rd = lerp(0.5, 0.2, c.bw);
    let a = (0.1 / rd).min(1.0) as f32;
    em.trap(R, Read, (0.65 - 0.5 * rd) * e, rd * e, a);
}

/// Slice selective inversion followed by a big spoiler. Returns the module duration.
fn inversion(em: &mut Emit, c: &Ctx, scale: f64) -> f64 {
    let amp = 0.4 + 0.6 * c.prep;
    em.trap(S, Layer::Slice, 0.0, 4e-3 * scale, 0.35);
    em.trap(S, Layer::Prep, 4.2e-3 * scale, 4e-3 * scale, amp);
    em.trap(R, Layer::Prep, 4.2e-3 * scale, 4e-3 * scale, 0.7 * amp);
    8.5e-3 * scale
}

// --- Sequences ------------------------------------------------------------------------------

fn gre(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    match st.phase {
        0 => {
            st.begin(c);
            st.fit(c, 0.0, u32::MAX);
            st.phase = 1;
            None
        }
        1 => {
            let o = GreOpts { selective: true, spoiled: true, balanced: false, bipolar: false };
            gre_kernel(em, c, c.tf, 2.0 * c.p - 1.0, 0.0, o);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 2;
            }
            st.used(c.tf)
        }
        _ => st.gap(c),
    }
}

fn ssfp(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    match st.phase {
        0 => {
            st.begin(c);
            st.fit(c, 0.0, u32::MAX);
            st.phase = 1;
            None
        }
        1 => {
            let o = GreOpts { selective: true, spoiled: false, balanced: true, bipolar: false };
            // Segmented acquisitions step through k-space within every train.
            let ky = if c.frac < 0.999 {
                2.0 * ((st.i as f32 / st.n as f32 + c.p) % 1.0) - 1.0
            } else {
                2.0 * c.p - 1.0
            };
            gre_kernel(em, c, c.tf, ky, 0.0, o);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 2;
            }
            st.used(c.tf)
        }
        _ => st.gap(c),
    }
}

fn localizer(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    match st.phase {
        0 => {
            st.begin(c);
            st.fit(c, 0.0, u32::MAX);
            st.phase = 1;
            None
        }
        1 => {
            // Every burst images a different plane.
            em.rot = c.rots[(c.plane + st.shot as usize) % 3];
            let o = GreOpts { selective: true, spoiled: true, balanced: false, bipolar: false };
            let ky = 2.0 * st.i as f32 / st.n as f32 - 1.0;
            gre_kernel(em, c, c.tf, ky, 0.0, o);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 2;
            }
            st.used(c.tf)
        }
        _ => st.gap(c),
    }
}

fn mprage(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    match st.phase {
        0 => {
            st.begin(c);
            let wait = 0.01 + (0.06 * c.t1 * c.ts.min(4.0)).min(0.5 * c.ts);
            st.fit(c, wait, 4096);
            st.phase = if c.ir_part == 1 { 2 } else { 1 };
            if c.ir_part == 2 {
                return None;
            }
            // Non-selective inversion: only its spoiler is audible.
            let amp = 0.3 + 0.7 * c.prep;
            em.trap(S, Layer::Prep, 0.5e-3, 6e-3, amp);
            em.trap(R, Layer::Prep, 0.5e-3, 6e-3, 0.7 * amp);
            st.used(wait)
        }
        1 => {
            let o = GreOpts { selective: false, spoiled: true, balanced: false, bipolar: false };
            // Partitions are the inner loop, phase encoding steps once per inversion.
            let kz = 2.0 * (st.i as f32 + 0.5) / st.n as f32 - 1.0;
            gre_kernel(em, c, c.tf, 2.0 * c.p - 1.0, kz, o);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 2;
            }
            st.used(c.tf)
        }
        _ => st.gap(c),
    }
}

fn dixon(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    match st.phase {
        0 => {
            st.begin(c);
            st.phase = 1;
            // Optional spectral fat saturation every segment.
            if c.prep > 0.02 {
                let d = 3e-3_f64.min(0.3 * c.ts);
                st.fit(c, d, u32::MAX);
                em.trap(S, Layer::Prep, 0.1 * d, 0.8 * d, c.prep);
                em.trap(P, Layer::Prep, 0.1 * d, 0.8 * d, 0.8 * c.prep);
                st.used(d)
            } else {
                st.fit(c, 0.0, u32::MAX);
                None
            }
        }
        1 => {
            let o = GreOpts { selective: false, spoiled: true, balanced: false, bipolar: true };
            let kz = 2.0 * ((st.i as f32 / st.n as f32 + 7.0 * c.p) % 1.0) - 1.0;
            gre_kernel(em, c, c.tf, 2.0 * c.p - 1.0, kz, o);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 2;
            }
            st.used(c.tf)
        }
        _ => {
            // With fat saturation the segments are back to back.
            st.phase = 0;
            st.shots_done += 1;
            if c.one_shot {
                return Some(0.0);
            }
            let rest = c.ts - st.t_used;
            (c.frac < 0.999 && rest > 1e-5).then_some(rest)
        }
    }
}

fn tse(st: &mut SeqState, c: &Ctx, em: &mut Emit, propeller: bool) -> Option<f64> {
    if propeller {
        // Each blade is a rotated copy of the same echo train.
        em.set_inplane(std::f32::consts::PI * (st.shot % 16) as f32 / 16.0);
    }
    match st.phase {
        0 => {
            st.begin(c);
            st.fit(c, 0.45 * c.tf, 512);
            st.phase = 1;
            if propeller {
                em.set_inplane(std::f32::consts::PI * (st.shot % 16) as f32 / 16.0);
            }
            let d = tse_excite(em, c, true);
            st.used(d)
        }
        1 => {
            let n = st.n as f32;
            let ky = if propeller {
                2.0 * (st.i as f32 + 0.5) / n - 1.0
            } else {
                2.0 * ((st.i as f32 / n + c.p) % 1.0) - 1.0
            };
            tse_echo(em, c, ky, None);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 2;
            }
            st.used(c.tf)
        }
        _ => st.gap(c),
    }
}

fn stir(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    match st.phase {
        0 => {
            st.begin(c);
            // The null point of fat: about 110 ms at 1 T, 160 at 3 T, 200 at 7 T in the middle.
            let ti = (lerp(0.04, 0.22, c.prep) * c.t1).min(0.45 * c.ts);
            st.fit(c, ti + 0.45 * c.tf, 512);
            match c.ir_part {
                1 => {
                    st.phase = 3;
                    let d = inversion(em, c, 1.0);
                    st.used(d)
                }
                2 => {
                    st.phase = 1;
                    None
                }
                _ => {
                    st.phase = 1;
                    inversion(em, c, (ti / 8.5e-3).min(1.0));
                    st.used(ti)
                }
            }
        }
        1 => {
            st.phase = 2;
            let d = tse_excite(em, c, true);
            st.used(d)
        }
        2 => {
            let ky = 2.0 * ((st.i as f32 / st.n as f32 + c.p) % 1.0) - 1.0;
            tse_echo(em, c, ky, None);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 3;
            }
            st.used(c.tf)
        }
        _ => st.gap(c),
    }
}

/// Interleaved FLAIR: the inversions of a group of slices, a pause while the fluid recovers
/// through zero, then the echo trains of those slices at the same spacing.
fn flair(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    let k = c.group.clamp(1, 32);
    let slot = 0.3 * c.ts / k as f64;
    match st.phase {
        0 => {
            st.begin(c);
            st.phase = if c.ir_part == 2 { 3 } else { 1 };
            None
        }
        1 => {
            inversion(em, c, (slot / 8.5e-3).min(1.0));
            st.j += 1;
            if st.j >= k {
                st.j = 0;
                st.phase = if c.ir_part == 1 { 6 } else { 2 };
            }
            st.used(slot)
        }
        2 => {
            st.phase = 3;
            st.used((0.04 * c.t1 * c.ts).min(0.2 * c.ts))
        }
        3 => {
            let room = (slot - 0.45 * c.tf).max(0.0) * c.frac.min(0.97) as f64;
            st.n = ((room / c.tf) as u32).clamp(1, 512);
            st.i = 0;
            st.delta = slot;
            st.phase = 4;
            let d = tse_excite(em, c, true);
            st.delta -= d;
            st.used(d)
        }
        4 => {
            let ky = 2.0 * ((st.i as f32 / st.n as f32 + c.p) % 1.0) - 1.0;
            tse_echo(em, c, ky, None);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 5;
            }
            st.delta -= c.tf;
            st.used(c.tf)
        }
        5 => {
            st.j += 1;
            st.phase = if st.j >= k { 6 } else { 3 };
            let d = st.delta;
            if d > 1e-5 {
                st.used(d)
            } else {
                None
            }
        }
        _ => {
            st.phase = 0;
            st.shots_done += 1;
            if c.one_shot {
                return Some(0.0);
            }
            let n = (st.t_used / c.ts - 1e-6).ceil().max(1.0);
            let g = n * c.ts - st.t_used;
            (g > 1e-5).then_some(g)
        }
    }
}

fn haste(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    match st.phase {
        0 => {
            st.begin(c);
            st.fit(c, 0.45 * c.tf, 1024);
            st.phase = 1;
            let d = tse_excite(em, c, true);
            st.used(d)
        }
        1 => {
            // Half-Fourier: start just below the centre of k-space and run to the edge.
            let ky = -0.15 + 1.15 * st.i as f32 / st.n as f32;
            tse_echo(em, c, ky, None);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 2;
            }
            st.used(c.tf)
        }
        _ => st.gap(c),
    }
}

fn tse3d(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    match st.phase {
        0 => {
            st.begin(c);
            st.fit(c, 0.45 * c.tf, 2048);
            st.phase = 1;
            let d = tse_excite(em, c, false);
            st.used(d)
        }
        1 => {
            let ky = 2.0 * (st.i as f32 + 0.5) / st.n as f32 - 1.0;
            tse_echo(em, c, ky, Some(2.0 * c.p - 1.0));
            st.i += 1;
            if st.i >= st.n {
                st.phase = 2;
            }
            st.used(c.tf)
        }
        _ => st.gap(c),
    }
}

/// Diffusion directions in scanner coordinates. The first volume is the b=0 image, without
/// any diffusion weighting.
const DIFF_DIRS: [[f32; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.8, 0.8, 0.0],
    [0.8, 0.0, 0.8],
    [0.0, 0.8, 0.8],
    [0.7, -0.7, 0.7],
];

fn epi(st: &mut SeqState, c: &Ctx, em: &mut Emit, diffusion: bool) -> Option<f64> {
    use Layer::*;
    match st.phase {
        0 => {
            st.begin(c);
            // The preparation has fixed physical durations, squeezed only if the shot is short.
            let fixed = if diffusion { 14.5e-3 } else { 7.5e-3 };
            let k = (0.45 * c.ts / fixed).min(1.0);
            let ms = 1e-3 * k;
            // Fat saturation spoilers.
            em.trap(S, Spoil, 0.2 * ms, 2.3 * ms, 0.8);
            em.trap(R, Spoil, 0.2 * ms, 2.3 * ms, 0.6);
            // Excitation.
            em.trap(S, Slice, 3.0 * ms, 3.0 * ms, 0.4);
            em.trap(S, Slice, 6.0 * ms, 1.0 * ms, -0.6);
            let mut t = 7.0 * ms;
            if diffusion {
                let delta = lerp(3e-3, 28e-3, c.prep).min((0.6 * c.ts - fixed * k) * 0.5).max(1e-3);
                let vol = ((c.p * 16.0) as usize) % 8;
                let dir = DIFF_DIRS[vol];
                t += 0.5 * ms;
                // Diffusion lobes run at the full gradient amplitude, far above anything the
                // imaging gradients use: they are the bang of every shot.
                const B: f32 = 2.4;
                em.trap_phys(dir, Prep, t, delta, B);
                t += delta;
                // Refocusing pulse between its crushers.
                em.trap(S, Spoil, t + 0.2 * ms, 1.0 * ms, 0.9);
                em.trap(S, Slice, t + 1.2 * ms, 3.0 * ms, 0.4);
                em.trap(S, Spoil, t + 4.2 * ms, 1.0 * ms, 0.9);
                t += 5.5 * ms;
                em.trap_phys(dir, Prep, t, delta, B);
                t += delta;
            }
            // Move to the corner of k-space.
            em.trap(R, Read, t, 1.2 * ms, -0.5);
            em.trap(P, Phase, t, 1.2 * ms, -0.5);
            t += 1.5 * ms;
            st.fit(c, t + 2e-3, 256);
            st.phase = 1;
            st.used(t)
        }
        1 => {
            let a = lerp(0.45, 0.95, c.bw) as f32;
            let h = 0.5 * c.tf;
            em.trap(R, Read, 0.0, h, a);
            em.trap(R, Read, h, h, -a);
            let w = (0.2 * c.tf).min(0.3e-3);
            em.trap(P, Phase, h - 0.5 * w, w, 0.25);
            em.trap(P, Phase, c.tf - w, w, 0.25);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 2;
            }
            st.used(c.tf)
        }
        2 => {
            st.phase = 3;
            em.trap(S, Spoil, 0.1e-3, 1.5e-3, 0.9);
            st.used(2e-3)
        }
        _ => st.gap(c),
    }
}

fn spiral(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    use Layer::*;
    match st.phase {
        0 => {
            st.begin(c);
            let d = (2.5 * c.tf).clamp(1e-3, 4e-3).min(0.3 * c.ts);
            st.fit(c, 1.4 * d + 2e-3, 4096);
            em.trap(S, Slice, 0.0, d, 0.45);
            em.trap(S, Slice, d, 0.35 * d, -0.6);
            st.phase = 1;
            st.used(1.4 * d)
        }
        1 => {
            let dur = st.n as f64 * c.tf;
            // Golden angle rotation between interleaves.
            let angle = st.shot as f32 * 2.399_963;
            let amp = lerp(0.5, 0.95, c.bw) as f32;
            em.spiral(0.0, dur, amp, 1.0 / c.tf, angle);
            st.phase = 2;
            st.used(dur)
        }
        2 => {
            st.phase = 3;
            em.trap(S, Spoil, 0.1e-3, 1.5e-3, 0.9);
            st.used(2e-3)
        }
        _ => st.gap(c),
    }
}

/// Single voxel calibration: three orthogonal slice selections with crushers, the way a
/// frequency or transmit gain prescan localizes its signal.
fn prescan(st: &mut SeqState, c: &Ctx, em: &mut Emit) -> Option<f64> {
    use Layer::*;
    match st.phase {
        0 => {
            st.begin(c);
            st.fit(c, 0.0, 4096);
            st.n = (st.n / 4).max(1);
            st.phase = 1;
            None
        }
        1 => {
            let e = c.tf;
            for (k, axis) in [S, P, R].into_iter().enumerate() {
                let t = k as f64 * e;
                em.trap(axis, Slice, t, 0.45 * e, 0.5);
                em.trap(axis, Spoil, t + 0.5 * e, 0.45 * e, 1.0);
            }
            em.trap(R, Read, 3.0 * e, 0.9 * e, 0.3);
            st.i += 1;
            if st.i >= st.n {
                st.phase = 2;
            }
            st.used(4.0 * e)
        }
        _ => st.gap(c),
    }
}

/// The cold head doesn't use the gradients. A "shot" is one cycle of the cooler.
fn idle(st: &mut SeqState, c: &Ctx) -> Option<f64> {
    match st.phase {
        0 => {
            st.begin(c);
            st.n = 2;
            st.phase = 1;
            st.used(c.ts)
        }
        _ => {
            st.phase = 0;
            st.shots_done += 1;
            c.one_shot.then_some(0.0)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Orientation
// ---------------------------------------------------------------------------------------------

/// The physical directions (X: left-right, Y: front-back, Z: along the bore) of the logical
/// read, phase and slice axes for a plane (0 axial, 1 sagittal, 2 coronal), tilted towards an
/// oblique slice and rotated in-plane (which swaps readout and phase encoding at 90 degrees).
pub fn orientation(plane: usize, tilt_deg: f32, rotate_deg: f32) -> Rot {
    const X: [f32; 3] = [1.0, 0.0, 0.0];
    const Y: [f32; 3] = [0.0, 1.0, 0.0];
    const Z: [f32; 3] = [0.0, 0.0, 1.0];
    let (r, p, s) = match plane {
        0 => (X, Y, Z),
        1 => (Z, Y, X),
        _ => (X, Z, Y),
    };
    let (st, ct) = tilt_deg.to_radians().sin_cos();
    let s2 = [0, 1, 2].map(|k| s[k] * ct + p[k] * st);
    let p2 = [0, 1, 2].map(|k| p[k] * ct - s[k] * st);
    let (sr, cr) = rotate_deg.to_radians().sin_cos();
    let r3 = [0, 1, 2].map(|k| r[k] * cr + p2[k] * sr);
    let p3 = [0, 1, 2].map(|k| p2[k] * cr - r[k] * sr);
    [r3, p3, s2]
}
