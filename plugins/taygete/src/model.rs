//! The persistent project model: kit (8 slots), beat (patterns), master and FX settings.
//!
//! Everything in here is plain serialisable data. The GUI edits a `Project`, then publishes an
//! immutable snapshot of it to the audio engine.

use serde::{Deserialize, Serialize};

pub const NUM_SLOTS: usize = 8;
/// The most steps (sixteenth notes) a bar can hold: enough for 8/4 or 16/8.
pub const MAX_STEPS: usize = 32;
pub const NUM_PATTERNS: usize = 2;
/// MIDI note that triggers slot 0. Slots map chromatically upwards from here.
pub const MIDI_BASE_NOTE: u8 = 36;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub enum Category {
    Kick,
    Snare,
    Clap,
    ClosedHat,
    OpenHat,
    Cymbal,
    Tom,
    Perc,
    Fx,
}

impl Category {
    pub const ALL: [Category; 9] = [
        Category::Kick,
        Category::Snare,
        Category::Clap,
        Category::ClosedHat,
        Category::OpenHat,
        Category::Cymbal,
        Category::Tom,
        Category::Perc,
        Category::Fx,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::Kick => "Kick",
            Category::Snare => "Snare",
            Category::Clap => "Clap",
            Category::ClosedHat => "Cl Hat",
            Category::OpenHat => "Op Hat",
            Category::Cymbal => "Cymbal",
            Category::Tom => "Tom",
            Category::Perc => "Perc",
            Category::Fx => "FX",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Category::Kick => "KICK",
            Category::Snare => "SNARE",
            Category::Clap => "CLAP",
            Category::ClosedHat => "CL HAT",
            Category::OpenHat => "OP HAT",
            Category::Cymbal => "CYMBAL",
            Category::Tom => "TOM",
            Category::Perc => "PERC",
            Category::Fx => "FX",
        }
    }
}

/// The role each slot plays by default. Used when auto-building kits and for factory beats.
pub const SLOT_ROLES: [Category; NUM_SLOTS] = [
    Category::Kick,
    Category::Snare,
    Category::Clap,
    Category::ClosedHat,
    Category::OpenHat,
    Category::Tom,
    Category::Perc,
    Category::Fx,
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SampleRef {
    pub path: String,
    pub name: String,
    pub category: Category,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StereoMode {
    Stereo,
    Mono,
    Swap,
    Left,
    Right,
}

impl StereoMode {
    pub const ALL: [StereoMode; 5] = [
        StereoMode::Stereo,
        StereoMode::Mono,
        StereoMode::Swap,
        StereoMode::Left,
        StereoMode::Right,
    ];
    pub fn label(self) -> &'static str {
        match self {
            StereoMode::Stereo => "Stereo",
            StereoMode::Mono => "Mono",
            StereoMode::Swap => "Swap L/R",
            StereoMode::Left => "Left only",
            StereoMode::Right => "Right only",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slot {
    pub sample: Option<SampleRef>,
    /// Neighbouring samples that "Wander" may substitute on individual hits.
    pub wander_pool: Vec<String>,
    /// Probability (0..1) that a hit plays a neighbour from the wander pool instead.
    pub wander: f32,

    pub volume: f32, // linear 0..1.5
    pub mute: bool,
    pub solo: bool,
    pub lock: bool,

    // Sample region
    pub start: f32, // 0..1
    pub end: f32,   // 0..1
    pub fade_in: f32,  // 0..1 of region
    pub fade_out: f32, // 0..1 of region
    pub stereo: StereoMode,
    pub invert: bool,

    pub pan: f32, // -1..1
    /// 0 = off, 1 = delay left, 2 = delay right
    pub haas: u8,

    pub transient: f32, // -1..1
    pub hold: f32,      // 0..1
    pub decay: f32,     // 0..1, 1 = off (full sample)

    pub pitch: f32, // semitones -12..12
    /// 0 = off, 1 = subtle, 2 = wide
    pub pitch_spread: u8,

    pub tone: f32,   // -1..1 tilt
    pub cut_lo: f32, // 0..1 (high-pass position)
    pub cut_hi: f32, // 0..1 (low-pass position)

    pub vel_volume: f32, // 0..1
    pub vel_start: f32,  // 0..1

    pub poly: bool,
    pub reverse: bool,
    /// 0 = none, 1..=4 mute group
    pub mute_group: u8,

    pub send: [f32; 2],
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            sample: None,
            wander_pool: Vec::new(),
            wander: 0.0,
            volume: 0.8,
            mute: false,
            solo: false,
            lock: false,
            start: 0.0,
            end: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            stereo: StereoMode::Stereo,
            invert: false,
            pan: 0.0,
            haas: 0,
            transient: 0.0,
            hold: 0.0,
            decay: 1.0,
            pitch: 0.0,
            pitch_spread: 0,
            tone: 0.0,
            cut_lo: 0.0,
            cut_hi: 1.0,
            vel_volume: 0.8,
            vel_start: 0.0,
            poly: true,
            reverse: false,
            mute_group: 0,
            send: [0.0, 0.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// 0 = no note, 1..=127 velocity
    pub vel: u8,
    /// Number of hits within this step. 0/1 = a single hit.
    pub roll: u8,
    /// Probability in percent that this step plays.
    pub chance: u8,
}

impl Default for Step {
    fn default() -> Self {
        Self { vel: 0, roll: 1, chance: 100 }
    }
}

impl Step {
    pub fn on(vel: u8) -> Self {
        Self { vel, roll: 1, chance: 100 }
    }
    pub fn is_on(&self) -> bool {
        self.vel > 0
    }
}

pub const ROLL_OPTIONS: [u8; 6] = [1, 2, 3, 4, 6, 8];

/// One lane of one pattern. Only the first `Beat::steps()` entries are played and shown; the
/// rest keep whatever they held, so shortening the bar and lengthening it again loses nothing.
pub type StepRow = [Step; MAX_STEPS];

/// The time signature of the beat. Steps are always sixteenth notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSig {
    pub num: u8,
    pub den: u8,
}

impl Default for TimeSig {
    fn default() -> Self {
        Self { num: 4, den: 4 }
    }
}

impl TimeSig {
    pub const DENS: [u8; 3] = [4, 8, 16];

    /// Length of one bar in steps.
    pub fn steps(self) -> usize {
        (self.num as usize * 16 / self.den.max(1) as usize).clamp(1, MAX_STEPS)
    }

    pub fn min_num(den: u8) -> u8 {
        if den >= 16 {
            2
        } else {
            1
        }
    }

    pub fn max_num(den: u8) -> u8 {
        (MAX_STEPS * den as usize / 16).min(16) as u8
    }

    pub fn sanitize(&mut self) {
        if !Self::DENS.contains(&self.den) {
            self.den = 4;
        }
        self.num = self.num.clamp(Self::min_num(self.den), Self::max_num(self.den));
    }

    /// Steps per beat as it is counted: dotted beats in compound meters (6/8, 9/8, 12/8),
    /// quarter notes otherwise.
    pub fn group(self) -> usize {
        match self.den {
            8 if self.num % 3 == 0 => 6,
            16 if self.num % 3 == 0 => 3,
            _ => 4,
        }
    }
}

/// Patterns are stored as plain lists so that state saved with a different row length (older
/// versions had 16 steps) still loads.
mod step_rows {
    use super::{Step, StepRow, MAX_STEPS, NUM_PATTERNS};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(rows: &[StepRow; NUM_PATTERNS], s: S) -> Result<S::Ok, S::Error> {
        let v: Vec<&[Step]> = rows.iter().map(|r| &r[..]).collect();
        v.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[StepRow; NUM_PATTERNS], D::Error> {
        let v: Vec<Vec<Step>> = Vec::deserialize(d)?;
        let mut out = [[Step::default(); MAX_STEPS]; NUM_PATTERNS];
        for (row, src) in out.iter_mut().zip(&v) {
            for (st, s) in row.iter_mut().zip(src) {
                *st = *s;
            }
        }
        Ok(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GrooveKind {
    Straight,
    Swing16,
    Swing8,
    Shuffle,
    LaidBack,
    Pushed,
    Drunk,
    Tight,
}

impl GrooveKind {
    pub const ALL: [GrooveKind; 8] = [
        GrooveKind::Straight,
        GrooveKind::Swing16,
        GrooveKind::Swing8,
        GrooveKind::Shuffle,
        GrooveKind::LaidBack,
        GrooveKind::Pushed,
        GrooveKind::Drunk,
        GrooveKind::Tight,
    ];
    pub fn label(self) -> &'static str {
        match self {
            GrooveKind::Straight => "Straight",
            GrooveKind::Swing16 => "Swing 16",
            GrooveKind::Swing8 => "Swing 8",
            GrooveKind::Shuffle => "Shuffle",
            GrooveKind::LaidBack => "Laid Back",
            GrooveKind::Pushed => "Pushed",
            GrooveKind::Drunk => "Drunk",
            GrooveKind::Tight => "Tight Accents",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Groove {
    pub kind: GrooveKind,
    pub amount: f32, // 0..1
}

impl Default for Groove {
    fn default() -> Self {
        Self { kind: GrooveKind::Swing16, amount: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lane {
    #[serde(with = "step_rows")]
    pub steps: [StepRow; NUM_PATTERNS],
    pub accent: bool,
    pub groove_individual: bool,
    pub groove: Groove,
    /// -0.5..0.5 steps
    pub nudge: f32,
}

impl Default for Lane {
    fn default() -> Self {
        Self {
            steps: [[Step::default(); MAX_STEPS]; NUM_PATTERNS],
            accent: true,
            groove_individual: false,
            groove: Groove::default(),
            nudge: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Chain {
    Off,
    AB,
    AAAB,
}

/// Accentuator periods, in steps.
pub const ACCENT_PERIODS: [f32; 4] = [8.0, 4.0, 3.0, 2.0];
pub const ACCENT_LABELS: [&str; 4] = ["1/2", "1/4", "3/16", "1/8"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Beat {
    pub lanes: [Lane; NUM_SLOTS],
    pub chain: Chain,
    /// Which pattern is shown (and played when the chain is off).
    pub show: usize,
    pub follow: bool,
    /// Accentuator amounts, -1..1 for each of `ACCENT_PERIODS`.
    pub accent: [f32; 4],
    pub groove: Groove,
    pub sig: TimeSig,
}

impl Default for Beat {
    fn default() -> Self {
        Self {
            lanes: Default::default(),
            chain: Chain::Off,
            show: 0,
            follow: true,
            accent: [0.0; 4],
            groove: Groove::default(),
            sig: TimeSig::default(),
        }
    }
}

impl Beat {
    /// Length of one bar in steps.
    pub fn steps(&self) -> usize {
        self.sig.steps()
    }

    /// Whether a step starts a beat of the bar.
    pub fn is_beat(&self, step: usize) -> bool {
        step % self.sig.group() == 0
    }

    /// How many bars the pattern chain takes to repeat.
    pub fn chain_bars(&self) -> usize {
        match self.chain {
            Chain::Off => 1,
            Chain::AB => 2,
            Chain::AAAB => 4,
        }
    }

    /// Which pattern plays in the given bar.
    pub fn pattern_for_bar(&self, bar: i64) -> usize {
        match self.chain {
            Chain::Off => self.show.min(NUM_PATTERNS - 1),
            Chain::AB => bar.rem_euclid(2) as usize,
            Chain::AAAB => (bar.rem_euclid(4) == 3) as usize,
        }
    }

    /// Velocity multiplier of the accentuator at a given step.
    pub fn accent_at(&self, step: f32) -> f32 {
        let mut m = 1.0f32;
        for (i, &amt) in self.accent.iter().enumerate() {
            if amt == 0.0 {
                continue;
            }
            let period = ACCENT_PERIODS[i];
            // Positive amounts accent the on-beats of the period, negative the off-beats.
            let phase = if amt > 0.0 { 0.0 } else { 0.5 };
            let pulse = 0.5 + 0.5 * (std::f32::consts::TAU * (step / period + phase)).cos();
            m *= 1.0 - amt.abs() * 0.85 * (1.0 - pulse);
        }
        m
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FxKind {
    Room,
    Hall,
    Plate,
    Cavern,
    PingPong,
    DottedEcho,
    Slapback,
    TripletEcho,
}

impl FxKind {
    pub const ALL: [FxKind; 8] = [
        FxKind::Room,
        FxKind::Hall,
        FxKind::Plate,
        FxKind::Cavern,
        FxKind::PingPong,
        FxKind::DottedEcho,
        FxKind::Slapback,
        FxKind::TripletEcho,
    ];
    pub fn label(self) -> &'static str {
        match self {
            FxKind::Room => "Small Room",
            FxKind::Hall => "Big Hall",
            FxKind::Plate => "Plate",
            FxKind::Cavern => "Cavern",
            FxKind::PingPong => "Ping Pong 1/8",
            FxKind::DottedEcho => "Dotted Echo",
            FxKind::Slapback => "Slapback 1/16",
            FxKind::TripletEcho => "Triplet Echo",
        }
    }
    pub fn is_reverb(self) -> bool {
        matches!(self, FxKind::Room | FxKind::Hall | FxKind::Plate | FxKind::Cavern)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FxUnit {
    pub kind: FxKind,
    pub on: bool,
    pub length: f32, // 0..1
    pub tone: f32,   // 0..1
    pub level: f32,  // 0..1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrunchKind {
    Tape,
    Tube,
    Fold,
    Bits,
    Crush12,
}

impl CrunchKind {
    pub const ALL: [CrunchKind; 5] = [
        CrunchKind::Tape,
        CrunchKind::Tube,
        CrunchKind::Fold,
        CrunchKind::Bits,
        CrunchKind::Crush12,
    ];
    pub fn label(self) -> &'static str {
        match self {
            CrunchKind::Tape => "Tape",
            CrunchKind::Tube => "Tube",
            CrunchKind::Fold => "Wavefold",
            CrunchKind::Bits => "8-Bit",
            CrunchKind::Crush12 => "Old Sampler",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Master {
    pub volume: f32,
    pub crunch_on: bool,
    pub crunch_kind: CrunchKind,
    pub crunch: f32,
    pub cut_on: bool,
    pub cut_lo: f32,
    pub cut_hi: f32,
    pub soft_clip: bool,
}

impl Default for Master {
    fn default() -> Self {
        Self {
            volume: 0.8,
            crunch_on: false,
            crunch_kind: CrunchKind::Tape,
            crunch: 0.3,
            cut_on: false,
            cut_lo: 0.0,
            cut_hi: 1.0,
            soft_clip: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub name: String,
    pub slots: [Slot; NUM_SLOTS],
    pub beat: Beat,
    pub kit_level: f32, // linear 0..1.5
    pub kit_pitch: f32, // semitones
    pub kit_send: [f32; 2],
    pub master: Master,
    pub fx: [FxUnit; 2],
    /// Tempo used when the host does not provide one / is stopped.
    pub tempo: f32,
    /// MIDI mode: the host transport does not run the built-in sequencer, so the kit is played
    /// by incoming notes alone. The plugin's own play button still auditions the pattern.
    pub midi_only: bool,
}

impl Default for Project {
    fn default() -> Self {
        let mut p = Self {
            name: "Init".into(),
            slots: Default::default(),
            beat: Beat::default(),
            kit_level: 1.0,
            kit_pitch: 0.0,
            kit_send: [1.0, 1.0],
            master: Master::default(),
            fx: [
                FxUnit { kind: FxKind::Room, on: true, length: 0.4, tone: 0.6, level: 0.7 },
                FxUnit { kind: FxKind::PingPong, on: true, length: 0.35, tone: 0.5, level: 0.6 },
            ],
            tempo: 120.0,
            midi_only: false,
        };
        // A simple starting beat so that pressing play does something.
        let k = &mut p.beat.lanes[0].steps;
        for pat in k.iter_mut() {
            for s in [0, 4, 8, 12] {
                pat[s] = Step::on(110);
            }
        }
        for pat in p.beat.lanes[1].steps.iter_mut() {
            pat[4] = Step::on(105);
            pat[12] = Step::on(105);
        }
        for pat in p.beat.lanes[3].steps.iter_mut() {
            for s in (0..16).step_by(2) {
                pat[s] = Step::on(if s % 4 == 0 { 100 } else { 70 });
            }
        }
        p
    }
}

impl Project {
    /// Forces every value into its valid range. Projects come from host state and preset
    /// files, which can be stale or hand-edited; the engine must never see NaN or wild values.
    pub fn sanitize(&mut self) {
        fn fix(v: &mut f32, lo: f32, hi: f32, default: f32) {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { default };
        }
        for s in self.slots.iter_mut() {
            fix(&mut s.wander, 0.0, 1.0, 0.0);
            fix(&mut s.volume, 0.0, 1.5, 0.8);
            fix(&mut s.start, 0.0, 1.0, 0.0);
            fix(&mut s.end, 0.0, 1.0, 1.0);
            fix(&mut s.fade_in, 0.0, 1.0, 0.0);
            fix(&mut s.fade_out, 0.0, 1.0, 0.0);
            fix(&mut s.pan, -1.0, 1.0, 0.0);
            fix(&mut s.transient, -1.0, 1.0, 0.0);
            fix(&mut s.hold, 0.0, 1.0, 0.0);
            fix(&mut s.decay, 0.0, 1.0, 1.0);
            fix(&mut s.pitch, -24.0, 24.0, 0.0);
            fix(&mut s.tone, -1.0, 1.0, 0.0);
            fix(&mut s.cut_lo, 0.0, 1.0, 0.0);
            fix(&mut s.cut_hi, 0.0, 1.0, 1.0);
            fix(&mut s.vel_volume, 0.0, 1.0, 0.8);
            fix(&mut s.vel_start, 0.0, 1.0, 0.0);
            s.send.iter_mut().for_each(|v| fix(v, 0.0, 1.0, 0.0));
            s.haas = s.haas.min(2);
            s.pitch_spread = s.pitch_spread.min(2);
            s.mute_group = s.mute_group.min(4);
            s.wander_pool.truncate(16);
        }
        for lane in self.beat.lanes.iter_mut() {
            fix(&mut lane.nudge, -0.5, 0.5, 0.0);
            fix(&mut lane.groove.amount, 0.0, 1.0, 0.0);
            for st in lane.steps.iter_mut().flatten() {
                st.vel = st.vel.min(127);
                st.roll = st.roll.clamp(1, 8);
                st.chance = st.chance.min(100);
            }
        }
        self.beat.sig.sanitize();
        self.beat.show = self.beat.show.min(NUM_PATTERNS - 1);
        self.beat.accent.iter_mut().for_each(|v| fix(v, -1.0, 1.0, 0.0));
        fix(&mut self.beat.groove.amount, 0.0, 1.0, 0.0);
        fix(&mut self.kit_level, 0.0, 1.5, 1.0);
        fix(&mut self.kit_pitch, -24.0, 24.0, 0.0);
        self.kit_send.iter_mut().for_each(|v| fix(v, 0.0, 1.0, 1.0));
        fix(&mut self.master.volume, 0.0, 1.0, 0.8);
        fix(&mut self.master.crunch, 0.0, 1.0, 0.3);
        fix(&mut self.master.cut_lo, 0.0, 1.0, 0.0);
        fix(&mut self.master.cut_hi, 0.0, 1.0, 1.0);
        for f in self.fx.iter_mut() {
            fix(&mut f.length, 0.0, 1.0, 0.4);
            fix(&mut f.tone, 0.0, 1.0, 0.5);
            fix(&mut f.level, 0.0, 1.0, 0.7);
        }
        fix(&mut self.tempo, 20.0, 400.0, 120.0);
    }
}

/// Maps a 0..1 control position to a frequency in Hz (20 Hz .. 20 kHz).
pub fn cut_to_hz(pos: f32) -> f32 {
    20.0 * 1000f32.powf(pos.clamp(0.0, 1.0))
}

/// Maps the decay knob to seconds. Returns `None` when the decay is off (knob at max).
pub fn decay_seconds(decay: f32) -> Option<f32> {
    if decay >= 0.995 {
        None
    } else {
        Some(0.015 * 300f32.powf(decay.clamp(0.0, 1.0)))
    }
}

pub fn hold_seconds(hold: f32) -> f32 {
    hold.clamp(0.0, 1.0).powi(2) * 1.0
}
