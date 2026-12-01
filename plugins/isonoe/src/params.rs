//! Host-visible parameters, and how they turn into the settings the signal chain runs on.

use std::sync::Arc;

use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::dsp::resonator::ResMode;
use crate::dsp::spectral::{Residual, ShiftMode};
use crate::dsp::Settings;
use crate::scales::{rotate, scale_name, NoteMode, NoteSet, PitchMap, Rounding, Timbre, CUSTOM_SCALE, NOTE_NAMES, SCALES};

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shift {
    Off,
    Partials,
    Notes,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quality {
    Tight,
    Even,
    Detailed,
    Deep,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Leftover {
    Keep,
    Snap,
    Mute,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Body {
    Modal,
    String,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Round {
    Nearest,
    Up,
    Down,
    Smart,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyMode {
    Snap,
    Hold,
    Mute,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum MidiMode {
    Off,
    /// Held notes name the pitch classes, in every octave.
    Scale,
    /// Held notes are the only landing spots.
    Notes,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum MidiIdle {
    /// With no key held, the key set on the panel applies.
    Key,
    /// The last notes played stay in force.
    Latch,
    /// The signal passes unprocessed.
    Dry,
    /// Nothing is heard.
    Silent,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outside {
    Pass,
    Mute,
}

/// What the editor remembers that is not a parameter.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct UiState {
    /// The style last chosen, for the header to show until something is changed.
    pub style: String,
    pub tab: usize,
}

impl Default for UiState {
    fn default() -> Self {
        Self { style: "Clear".into(), tab: 0 }
    }
}

#[derive(Params)]
pub struct NoteParams {
    /// Whether sounds may land on this note. Used when the scale is set to Custom.
    #[id = "on"]
    pub on: BoolParam,
    /// Sends sounds at this note elsewhere, by this many semitones.
    #[id = "move"]
    pub route: IntParam,
    #[id = "mode"]
    pub mode: EnumParam<KeyMode>,
}

#[derive(Params)]
pub struct IsonoeParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    #[persist = "ui"]
    pub ui: RwLock<UiState>,

    #[id = "bypass"]
    pub bypass: BoolParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "gain"]
    pub gain: FloatParam,
    #[id = "limiter"]
    pub limiter: BoolParam,

    #[id = "root"]
    pub root: IntParam,
    #[id = "scale"]
    pub scale: IntParam,
    #[nested(array, group = "Notes")]
    pub notes: [NoteParams; 12],
    #[id = "rounding"]
    pub rounding: EnumParam<Round>,
    #[id = "midi"]
    pub midi_mode: EnumParam<MidiMode>,
    #[id = "midi_idle"]
    pub midi_idle: EnumParam<MidiIdle>,

    #[id = "shift"]
    pub shift: EnumParam<Shift>,
    #[id = "quality"]
    pub quality: EnumParam<Quality>,
    #[id = "transpose"]
    pub transpose: FloatParam,
    #[id = "feel"]
    pub feel: FloatParam,
    #[id = "threshold"]
    pub threshold: FloatParam,
    #[id = "glide"]
    pub glide: FloatParam,
    #[id = "purify"]
    pub purify: FloatParam,
    #[id = "focus"]
    pub focus: FloatParam,
    #[id = "onset"]
    pub onset: FloatParam,
    #[id = "leftover"]
    pub leftover: EnumParam<Leftover>,
    #[id = "voices"]
    pub voices: IntParam,

    #[id = "lo"]
    pub lo: FloatParam,
    #[id = "hi"]
    pub hi: FloatParam,
    #[id = "outside"]
    pub outside: EnumParam<Outside>,

    #[id = "body"]
    pub body: EnumParam<Body>,
    #[id = "resonance"]
    pub resonance: FloatParam,
    #[id = "decay"]
    pub decay: FloatParam,
    #[id = "damping"]
    pub damping: FloatParam,
    #[id = "tone"]
    pub tone: FloatParam,
    #[id = "spread"]
    pub spread: FloatParam,

    #[id = "morph"]
    pub morph: FloatParam,
    #[id = "gate_on"]
    pub gate_on: BoolParam,
    #[id = "gate"]
    pub gate: FloatParam,

    #[id = "harmonics"]
    pub harmonics: IntParam,
    #[id = "harm_slope"]
    pub harm_slope: FloatParam,
    #[id = "harm_even"]
    pub harm_even: FloatParam,
    #[id = "harm_stretch"]
    pub harm_stretch: FloatParam,
    #[id = "harm_force"]
    pub harm_force: FloatParam,

    #[id = "ref"]
    pub reference: FloatParam,
    #[id = "tune"]
    pub tune: FloatParam,
}

fn percent(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_unit(" %")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

fn time(name: &str, default: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min: 0.0, max, factor: FloatRange::skew_factor(-1.5) })
        .with_unit(" ms")
        .with_value_to_string(formatters::v2s_f32_rounded(0))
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

impl Default for IsonoeParams {
    fn default() -> Self {
        // C major to begin with.
        let major = SCALES[0].mask;
        Self {
            editor_state: EguiState::from_size(crate::gui::WIDTH, crate::gui::HEIGHT),
            ui: RwLock::new(UiState::default()),

            bypass: BoolParam::new("Bypass", false).make_bypass(),
            mix: percent("Amount", 1.0),
            gain: FloatParam::new("Output", 1.0, FloatRange::Skewed { min: util::db_to_gain(-24.0), max: util::db_to_gain(12.0), factor: FloatRange::gain_skew_factor(-24.0, 12.0) })
                .with_unit(" dB")
                .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
                .with_string_to_value(formatters::s2v_f32_gain_to_db()),
            limiter: BoolParam::new("Limiter", true),

            root: IntParam::new("Root", 0, IntRange::Linear { min: 0, max: 11 })
                .with_value_to_string(Arc::new(|v| NOTE_NAMES[v.rem_euclid(12) as usize].to_string()))
                .with_string_to_value(Arc::new(|s| NOTE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(s.trim())).map(|i| i as i32))),
            scale: IntParam::new("Scale", 0, IntRange::Linear { min: 0, max: CUSTOM_SCALE as i32 })
                .with_value_to_string(Arc::new(|v| scale_name(v as usize).to_string()))
                .with_string_to_value(Arc::new(|s| (0..=CUSTOM_SCALE).find(|&i| scale_name(i).eq_ignore_ascii_case(s.trim())).map(|i| i as i32))),
            notes: std::array::from_fn(|i| NoteParams {
                on: BoolParam::new(format!("{} On", NOTE_NAMES[i]), major & (1 << i) != 0),
                route: IntParam::new(format!("{} Move", NOTE_NAMES[i]), 0, IntRange::Linear { min: -6, max: 6 }).with_unit(" st"),
                mode: EnumParam::new(format!("{} Mode", NOTE_NAMES[i]), KeyMode::Snap),
            }),
            rounding: EnumParam::new("Rounding", Round::Nearest),
            midi_mode: EnumParam::new("MIDI", MidiMode::Off),
            midi_idle: EnumParam::new("MIDI Idle", MidiIdle::Key),

            shift: EnumParam::new("Shift", Shift::Partials),
            quality: EnumParam::new("Quality", Quality::Detailed),
            transpose: FloatParam::new("Transpose", 0.0, FloatRange::Linear { min: -12.0, max: 12.0 })
                .with_step_size(0.01)
                .with_unit(" st")
                .with_value_to_string(formatters::v2s_f32_rounded(2)),
            feel: percent("Feel", 0.0),
            threshold: FloatParam::new("Threshold", 0.0, FloatRange::Linear { min: 0.0, max: 50.0 }).with_unit(" ct").with_value_to_string(formatters::v2s_f32_rounded(0)),
            glide: time("Glide", 0.0, 1000.0),
            purify: percent("Purify", 0.5),
            focus: percent("Focus", 0.0),
            onset: time("Attack", 0.0, 150.0),
            leftover: EnumParam::new("Leftover", Leftover::Keep),
            voices: IntParam::new("Voices", 8, IntRange::Linear { min: 1, max: 16 }),

            lo: hertz("Low Edge", 40.0, 20.0, 2000.0),
            hi: hertz("High Edge", 16000.0, 200.0, 20000.0),
            outside: EnumParam::new("Outside", Outside::Pass),

            body: EnumParam::new("Resonator", Body::Modal),
            resonance: percent("Resonance", 0.0),
            decay: FloatParam::new("Decay", 0.8, FloatRange::Skewed { min: 0.03, max: 20.0, factor: FloatRange::skew_factor(-2.0) })
                .with_value_to_string(Arc::new(|v| if v < 1.0 { format!("{:.0} ms", v * 1000.0) } else { format!("{v:.2} s") })),
            damping: percent("Damping", 0.5),
            tone: FloatParam::new("Tone", 0.0, FloatRange::Linear { min: -1.0, max: 1.0 }).with_value_to_string(Arc::new(|v| format!("{:+.0} %", v * 100.0))),
            spread: percent("Spread", 0.3),

            morph: percent("Morph", 0.0),
            gate_on: BoolParam::new("Gate", false),
            gate: FloatParam::new("Gate Threshold", -50.0, FloatRange::Linear { min: -90.0, max: 0.0 }).with_unit(" dB").with_value_to_string(formatters::v2s_f32_rounded(0)),

            harmonics: IntParam::new("Harmonics", 8, IntRange::Linear { min: 1, max: 32 }),
            harm_force: percent("Timbre Strength", 0.0),
            harm_slope: FloatParam::new("Harmonic Slope", 0.0, FloatRange::Linear { min: -1.0, max: 3.0 })
                .with_value_to_string(Arc::new(|v| format!("{:+.1} dB/oct", -6.02 * v))),
            harm_even: percent("Even Harmonics", 1.0),
            harm_stretch: FloatParam::new("Harmonic Stretch", 1.0, FloatRange::Linear { min: 0.8, max: 1.25 }).with_value_to_string(Arc::new(|v| format!("{:.1} %", v * 100.0))),

            reference: FloatParam::new("Reference", 440.0, FloatRange::Linear { min: 400.0, max: 480.0 }).with_step_size(0.1).with_unit(" Hz").with_value_to_string(formatters::v2s_f32_rounded(1)),
            tune: FloatParam::new("Tune", 0.0, FloatRange::Linear { min: -100.0, max: 100.0 }).with_unit(" ct").with_value_to_string(formatters::v2s_f32_rounded(0)),
        }
    }
}

/// The notes held on the MIDI input, and the last set that was played.
#[derive(Clone, Copy, Default)]
pub struct MidiState {
    pub held: NoteSet,
    pub latched: NoteSet,
}

impl MidiState {
    pub fn note_on(&mut self, note: u8) {
        self.held.set(note, true);
        self.latched = self.held;
    }
    pub fn note_off(&mut self, note: u8) {
        self.held.set(note, false);
    }
}

impl IsonoeParams {
    /// The pitch classes of the key set on the panel (bit 0 is C).
    pub fn key_mask(&self) -> u16 {
        let scale = self.scale.value() as usize;
        match SCALES.get(scale) {
            Some(s) => rotate(s.mask, self.root.value() as usize),
            None => (0..12).fold(0, |m, i| m | ((self.notes[i].on.value() as u16) << i)),
        }
    }

    pub fn settings(&self, midi: &MidiState) -> Settings {
        let mut map = PitchMap {
            allowed: self.key_mask(),
            route: std::array::from_fn(|i| self.notes[i].route.value() as i8),
            mode: std::array::from_fn(|i| match self.notes[i].mode.value() {
                KeyMode::Snap => NoteMode::Snap,
                KeyMode::Hold => NoteMode::Hold,
                KeyMode::Mute => NoteMode::Mute,
            }),
            rounding: match self.rounding.value() {
                Round::Nearest => Rounding::Nearest,
                Round::Up => Rounding::Up,
                Round::Down => Rounding::Down,
                Round::Smart => Rounding::Smart,
            },
            exact: None,
            timbre: Some(Timbre { count: self.harmonics.value() as u8, slope: self.harm_slope.value(), even: self.harm_even.value(), stretch: self.harm_stretch.value(), force: self.harm_force.value() }),
        };
        let mut dry = self.bypass.value();
        let mut silent = false;
        let mode = self.midi_mode.value();
        if mode != MidiMode::Off {
            let notes = if !midi.held.is_empty() {
                Some(midi.held)
            } else {
                match self.midi_idle.value() {
                    MidiIdle::Key => None,
                    MidiIdle::Latch => (!midi.latched.is_empty()).then_some(midi.latched),
                    MidiIdle::Dry => {
                        dry = true;
                        None
                    }
                    MidiIdle::Silent => {
                        silent = true;
                        None
                    }
                }
            };
            // Silent: nothing comes in, and with no landing notes left what is still ringing dies
            // away quickly.
            let notes = if silent { Some(NoteSet::default()) } else { notes };
            if let Some(notes) = notes {
                match mode {
                    MidiMode::Scale => map.allowed = notes.classes(),
                    _ => map.exact = Some(notes),
                }
            }
        }
        Settings {
            map,
            ref_hz: self.reference.value(),
            tune_cents: self.tune.value(),
            shift: match self.shift.value() {
                Shift::Off => None,
                Shift::Partials => Some(ShiftMode::Partials),
                Shift::Notes => Some(ShiftMode::Notes),
            },
            quality: self.quality.value() as usize,
            transpose: self.transpose.value(),
            feel: self.feel.value(),
            threshold_cents: self.threshold.value(),
            glide_ms: self.glide.value(),
            purify: self.purify.value(),
            focus: self.focus.value(),
            onset_ms: self.onset.value(),
            residual: match self.leftover.value() {
                Leftover::Keep => Residual::Keep,
                Leftover::Snap => Residual::Snap,
                Leftover::Mute => Residual::Mute,
            },
            voices: self.voices.value() as usize,
            lo_hz: self.lo.value(),
            hi_hz: self.hi.value(),
            outside_mute: self.outside.value() == Outside::Mute,
            res_mode: match self.body.value() {
                Body::Modal => ResMode::Modal,
                Body::String => ResMode::String,
            },
            res_mix: self.resonance.value(),
            decay: self.decay.value(),
            keytrack: self.damping.value(),
            tone: self.tone.value(),
            spread: self.spread.value(),
            morph: self.morph.value(),
            gate_db: self.gate_on.value().then(|| self.gate.value()),
            mix: if dry { 0.0 } else { self.mix.value() },
            gain: if self.bypass.value() { 1.0 } else { self.gain.value() },
            limiter: self.limiter.value(),
            open: !silent || self.bypass.value(),
        }
    }
}
