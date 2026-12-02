//! Host-visible parameters, and how they turn into the settings the engine runs on.

use std::sync::Arc;

use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::dsp::curve::{Curve, Law, Spacing, Steps, POINTS};
use crate::dsp::{Mode, Settings, MAX_ECHO, VOICES};

pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

const fn mask(notes: &[u8]) -> u16 {
    let (mut m, mut i) = (0, 0);
    while i < notes.len() {
        m |= 1 << notes[i];
        i += 1;
    }
    m
}

/// Scales for stepped curves: a name and the pitch classes relative to the root.
pub const SCALES: &[(&str, u16)] = &[
    ("Major", mask(&[0, 2, 4, 5, 7, 9, 11])),
    ("Minor", mask(&[0, 2, 3, 5, 7, 8, 10])),
    ("Dorian", mask(&[0, 2, 3, 5, 7, 9, 10])),
    ("Phrygian", mask(&[0, 1, 3, 5, 7, 8, 10])),
    ("Lydian", mask(&[0, 2, 4, 6, 7, 9, 11])),
    ("Mixolydian", mask(&[0, 2, 4, 5, 7, 9, 10])),
    ("Harmonic minor", mask(&[0, 2, 3, 5, 7, 8, 11])),
    ("Major pentatonic", mask(&[0, 2, 4, 7, 9])),
    ("Minor pentatonic", mask(&[0, 3, 5, 7, 10])),
    ("Whole tone", mask(&[0, 2, 4, 6, 8, 10])),
    ("Major triad", mask(&[0, 4, 7])),
    ("Minor triad", mask(&[0, 3, 7])),
    ("Seventh", mask(&[0, 4, 7, 10])),
    ("Fifths", mask(&[0, 7])),
    // The notes of this one are a parameter of their own.
    ("Custom", 0),
];

/// The index of the scale whose notes are set one by one.
pub const CUSTOM_SCALE: usize = SCALES.len() - 1;

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModeParam {
    Path,
    Resonator,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum LawParam {
    Whistler,
    Nose,
    Pulsar,
    Pipe,
    Spring,
    Swell,
    Even,
    Drawn,
}

impl LawParam {
    pub fn law(self) -> Law {
        match self {
            LawParam::Whistler => Law::Whistler,
            LawParam::Nose => Law::Nose,
            LawParam::Pulsar => Law::Pulsar,
            LawParam::Pipe => Law::Pipe,
            LawParam::Spring => Law::Spring,
            LawParam::Swell => Law::Swell,
            LawParam::Even => Law::Even,
            LawParam::Drawn => Law::Drawn,
        }
    }
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum StepsParam {
    Off,
    Semitones,
    Scale,
    Octaves,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpacingParam {
    Curve,
    Even,
}

/// Note values for the times that follow the tempo.
#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Division {
    #[name = "1/64"]
    D64,
    #[name = "1/32"]
    D32,
    #[name = "1/16 T"]
    D16T,
    #[name = "1/16"]
    D16,
    #[name = "1/8 T"]
    D8T,
    #[name = "1/16 D"]
    D16D,
    #[name = "1/8"]
    D8,
    #[name = "1/4 T"]
    D4T,
    #[name = "1/8 D"]
    D8D,
    #[name = "1/4"]
    D4,
    #[name = "1/4 D"]
    D4D,
    #[name = "1/2"]
    D2,
    #[name = "1/2 D"]
    D2D,
    #[name = "1 bar"]
    Bar,
    #[name = "2 bars"]
    Bars2,
}

impl Division {
    /// Length in quarter notes.
    pub fn beats(self) -> f32 {
        match self {
            Division::D64 => 0.0625,
            Division::D32 => 0.125,
            Division::D16T => 1.0 / 6.0,
            Division::D16 => 0.25,
            Division::D8T => 1.0 / 3.0,
            Division::D16D => 0.375,
            Division::D8 => 0.5,
            Division::D4T => 2.0 / 3.0,
            Division::D8D => 0.75,
            Division::D4 => 1.0,
            Division::D4D => 1.5,
            Division::D2 => 2.0,
            Division::D2D => 3.0,
            Division::Bar => 4.0,
            Division::Bars2 => 8.0,
        }
    }
}

/// What the editor remembers that is not a parameter.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct UiState {
    /// The scene last chosen, for the header to show until something is changed.
    pub scene: String,
    /// How much time the chart shows: an index into the editor's list of spans.
    pub zoom: usize,
}

impl Default for UiState {
    fn default() -> Self {
        Self { scene: "Whistler".into(), zoom: 3 }
    }
}

#[derive(Params)]
pub struct AnankeParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    #[persist = "ui"]
    pub ui: RwLock<UiState>,
    /// The curve drawn by hand: `POINTS` values from 0 (first to arrive) to 1 (last), six to the
    /// octave from 20 Hz up. Kept with the project, but not something a host can automate.
    #[persist = "drawn"]
    pub drawn: RwLock<Vec<f32>>,

    #[id = "bypass"]
    pub bypass: BoolParam,
    #[id = "mode"]
    pub mode: EnumParam<ModeParam>,

    #[id = "law"]
    pub law: EnumParam<LawParam>,
    #[id = "shape"]
    pub shape: FloatParam,
    #[id = "reverse"]
    pub reverse: BoolParam,
    #[id = "lo"]
    pub lo: FloatParam,
    #[id = "hi"]
    pub hi: FloatParam,

    #[id = "steps"]
    pub steps: EnumParam<StepsParam>,
    #[id = "spacing"]
    pub spacing: EnumParam<SpacingParam>,
    #[id = "wrap"]
    pub wrap: BoolParam,
    #[id = "root"]
    pub root: IntParam,
    #[id = "scale"]
    pub scale: IntParam,
    /// The notes of the custom scale, a bit for each semitone above the root.
    #[id = "custom"]
    pub custom: IntParam,

    #[id = "distance"]
    pub distance: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "division"]
    pub division: EnumParam<Division>,
    #[id = "anchor_on"]
    pub anchor_on: BoolParam,
    #[id = "anchor"]
    pub anchor: FloatParam,

    #[id = "echo"]
    pub echo: FloatParam,
    #[id = "echo_sync"]
    pub echo_sync: BoolParam,
    #[id = "echo_div"]
    pub echo_division: EnumParam<Division>,
    #[id = "feedback"]
    pub feedback: FloatParam,
    #[id = "damping"]
    pub damping: FloatParam,
    #[id = "stereo"]
    pub stereo: FloatParam,

    #[id = "stiffness"]
    pub stiffness: FloatParam,
    #[id = "pitch"]
    pub pitch: IntParam,
    #[id = "gate"]
    pub gate: BoolParam,

    #[id = "limiter"]
    pub limiter: BoolParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "gain"]
    pub gain: FloatParam,
}

fn percent(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_unit(" %")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

fn bipolar(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: -1.0, max: 1.0 })
        .with_value_to_string(Arc::new(|v| format!("{:+.0} %", v * 100.0)))
        .with_string_to_value(Arc::new(|s| s.trim().trim_end_matches('%').trim().parse::<f32>().ok().map(|v| v / 100.0)))
}

fn time(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(Arc::new(|v| if v >= 1000.0 { format!("{:.2} s", v / 1000.0) } else if v >= 100.0 { format!("{v:.0} ms") } else { format!("{v:.1} ms") }))
        .with_string_to_value(Arc::new(|s| {
            let s = s.trim().to_lowercase();
            match s.strip_suffix("ms") {
                Some(n) => n.trim().parse::<f32>().ok(),
                None => match s.strip_suffix('s') {
                    Some(n) => n.trim().parse::<f32>().ok().map(|v| v * 1000.0),
                    None => s.parse::<f32>().ok(),
                },
            }
        }))
}

fn hertz(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(Arc::new(|v| if v >= 1000.0 { format!("{:.2} kHz", v / 1000.0) } else { format!("{v:.0} Hz") }))
        .with_string_to_value(Arc::new(|s| {
            let s = s.trim().to_lowercase();
            let (num, mul) = match s.strip_suffix("khz").or(s.strip_suffix('k')) {
                Some(n) => (n, 1000.0),
                None => (s.trim_end_matches("hz"), 1.0),
            };
            num.trim().parse::<f32>().ok().map(|v| v * mul)
        }))
}

/// "A2" for 45.
pub fn note_name(note: i32) -> String {
    format!("{}{}", NOTE_NAMES[note.rem_euclid(12) as usize], note.div_euclid(12) - 1)
}

impl Default for AnankeParams {
    fn default() -> Self {
        Self {
            editor_state: EguiState::from_size(crate::gui::WIDTH, crate::gui::HEIGHT),
            ui: RwLock::new(UiState::default()),
            drawn: RwLock::new(Curve::default().drawn.to_vec()),

            bypass: BoolParam::new("Bypass", false).make_bypass(),
            mode: EnumParam::new("Mode", ModeParam::Path),

            law: EnumParam::new("Law", LawParam::Whistler),
            shape: percent("Shape", 0.5),
            reverse: BoolParam::new("Reverse", false),
            lo: hertz("Low Edge", 300.0, 20.0, 5000.0),
            hi: hertz("High Edge", 9000.0, 200.0, 20000.0),

            steps: EnumParam::new("Steps", StepsParam::Off),
            spacing: EnumParam::new("Step Spacing", SpacingParam::Curve),
            wrap: BoolParam::new("Octave Repeat", false),
            root: IntParam::new("Root", 0, IntRange::Linear { min: 0, max: 11 })
                .with_value_to_string(Arc::new(|v| NOTE_NAMES[v.rem_euclid(12) as usize].to_string()))
                .with_string_to_value(Arc::new(|s| NOTE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(s.trim())).map(|i| i as i32))),
            scale: IntParam::new("Scale", 0, IntRange::Linear { min: 0, max: SCALES.len() as i32 - 1 })
                .with_value_to_string(Arc::new(|v| SCALES[(v.max(0) as usize).min(SCALES.len() - 1)].0.to_string()))
                .with_string_to_value(Arc::new(|s| SCALES.iter().position(|(n, _)| n.eq_ignore_ascii_case(s.trim())).map(|i| i as i32))),

            custom: IntParam::new("Custom Scale", SCALES[0].1 as i32, IntRange::Linear { min: 1, max: 4095 }),

            distance: time("Distance", 900.0, 0.0, 4000.0),
            sync: BoolParam::new("Distance Sync", false),
            division: EnumParam::new("Distance Note", Division::D8),
            anchor_on: BoolParam::new("Anchor", false),
            anchor: hertz("Anchor Frequency", 200.0, 20.0, 20000.0),

            echo: time("Echo", 500.0, 1.0, MAX_ECHO * 1000.0),
            echo_sync: BoolParam::new("Echo Sync", false),
            echo_division: EnumParam::new("Echo Note", Division::D4),
            feedback: bipolar("Feedback", 0.0),
            damping: hertz("Damping", 12000.0, 200.0, 20000.0),
            stereo: bipolar("Stereo", 0.0),

            stiffness: percent("Stiffness", 0.35),
            pitch: IntParam::new("Pitch", 45, IntRange::Linear { min: 24, max: 96 })
                .with_value_to_string(Arc::new(note_name))
                .with_string_to_value(Arc::new(|s| (24..=96).find(|n| note_name(*n).eq_ignore_ascii_case(s.trim())).or_else(|| s.trim().parse().ok()))),
            gate: BoolParam::new("Gate", false),

            limiter: BoolParam::new("Limiter", true),
            mix: percent("Mix", 1.0),
            gain: FloatParam::new("Output", 1.0, FloatRange::Skewed { min: util::db_to_gain(-24.0), max: util::db_to_gain(12.0), factor: FloatRange::gain_skew_factor(-24.0, 12.0) })
                .with_unit(" dB")
                .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
                .with_string_to_value(formatters::s2v_f32_gain_to_db()),
        }
    }
}

/// The keys held on the MIDI input, in the order they went down, and the last chord played.
#[derive(Clone, Copy, Default)]
pub struct MidiState {
    held: [u8; 16],
    held_count: usize,
    pub latched: [u8; VOICES],
    pub latched_count: usize,
}

impl MidiState {
    pub fn note_on(&mut self, note: u8) {
        self.note_off(note);
        if self.held_count == self.held.len() {
            self.held.copy_within(1.., 0);
            self.held_count -= 1;
        }
        self.held[self.held_count] = note;
        self.held_count += 1;
        // The chord is whatever is down now: the latest six of it.
        let from = self.held_count.saturating_sub(VOICES);
        self.latched_count = self.held_count - from;
        self.latched[..self.latched_count].copy_from_slice(&self.held[from..self.held_count]);
    }

    pub fn note_off(&mut self, note: u8) {
        if let Some(i) = self.held[..self.held_count].iter().position(|n| *n == note) {
            self.held.copy_within(i + 1..self.held_count, i);
            self.held_count -= 1;
        }
    }

    pub fn any_down(&self) -> bool {
        self.held_count > 0
    }
}

impl AnankeParams {
    /// The drawn curve as the engine wants it, or `None` if the editor is writing it right now.
    pub fn drawn_points(&self) -> Option<[f32; POINTS]> {
        let drawn = self.drawn.try_read()?;
        Some(std::array::from_fn(|i| drawn.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0)))
    }

    pub fn curve(&self, drawn: &[f32; POINTS]) -> Curve {
        Curve {
            law: self.law.value().law(),
            shape: self.shape.value(),
            reverse: self.reverse.value(),
            lo: self.lo.value(),
            hi: self.hi.value(),
            drawn: *drawn,
            steps: match self.steps.value() {
                StepsParam::Off => Steps::Off,
                StepsParam::Semitones => Steps::Semitones,
                StepsParam::Scale => Steps::Scale,
                StepsParam::Octaves => Steps::Octaves,
            },
            spacing: match self.spacing.value() {
                SpacingParam::Curve => Spacing::Curve,
                SpacingParam::Even => Spacing::Even,
            },
            wrap: self.wrap.value(),
            root: self.root.value().rem_euclid(12) as u8,
            scale: self.scale_mask(),
        }
    }

    /// The notes of the scale in force, a bit for each semitone above the root.
    pub fn scale_mask(&self) -> u16 {
        let index = (self.scale.value().max(0) as usize).min(SCALES.len() - 1);
        if index == CUSTOM_SCALE {
            self.custom.value().clamp(1, 4095) as u16
        } else {
            SCALES[index].1
        }
    }

    /// The distance in seconds at this tempo.
    pub fn distance_seconds(&self, tempo: f32) -> f32 {
        if self.sync.value() {
            self.division.value().beats() * 60.0 / tempo.max(20.0)
        } else {
            self.distance.value() / 1000.0
        }
    }

    pub fn echo_seconds(&self, tempo: f32) -> f32 {
        if self.echo_sync.value() {
            (self.echo_division.value().beats() * 60.0 / tempo.max(20.0)).min(MAX_ECHO)
        } else {
            self.echo.value() / 1000.0
        }
    }

    pub fn settings(&self, midi: &MidiState, tempo: f32, drawn: &[f32; POINTS]) -> Settings {
        let (mut notes, mut count) = (midi.latched, midi.latched_count);
        if count == 0 {
            notes[0] = self.pitch.value() as u8;
            count = 1;
        }
        Settings {
            mode: match self.mode.value() {
                ModeParam::Path => Mode::Path,
                ModeParam::Resonator => Mode::Resonator,
            },
            curve: self.curve(drawn),
            distance: self.distance_seconds(tempo),
            anchor: self.anchor_on.value().then(|| self.anchor.value()),
            echo: self.echo_seconds(tempo),
            feedback: self.feedback.value(),
            damping: self.damping.value(),
            stereo: self.stereo.value(),
            stiffness: self.stiffness.value(),
            notes,
            count,
            gate: !self.gate.value() || midi.any_down(),
            limiter: self.limiter.value(),
            mix: self.mix.value(),
            gain: self.gain.value(),
            bypass: self.bypass.value(),
        }
    }
}
