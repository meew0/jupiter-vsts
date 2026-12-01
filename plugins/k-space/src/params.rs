//! The plugin's parameters and how they map onto the engine.

use crate::engine::{self, seq::Seq};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::Arc;

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum SeqParam {
    #[id = "prescan"]
    #[name = "Prescan"]
    Prescan,
    #[id = "localizer"]
    #[name = "Localizer"]
    Localizer,
    #[id = "gre"]
    #[name = "Gradient Echo"]
    Gre,
    #[id = "ssfp"]
    #[name = "Balanced SSFP"]
    Ssfp,
    #[id = "mprage"]
    #[name = "MP-RAGE"]
    Mprage,
    #[id = "dixon"]
    #[name = "3D Dixon"]
    Dixon,
    #[id = "tse"]
    #[name = "Turbo Spin Echo"]
    Tse,
    #[id = "stir"]
    #[name = "STIR"]
    Stir,
    #[id = "flair"]
    #[name = "FLAIR"]
    Flair,
    #[id = "haste"]
    #[name = "Single-shot TSE"]
    Haste,
    #[id = "tse3d"]
    #[name = "3D TSE"]
    Tse3d,
    #[id = "propeller"]
    #[name = "PROPELLER"]
    Propeller,
    #[id = "epi"]
    #[name = "EPI"]
    Epi,
    #[id = "dwi"]
    #[name = "Diffusion EPI"]
    Dwi,
    #[id = "spiral"]
    #[name = "Spiral"]
    Spiral,
    #[id = "coldhead"]
    #[name = "Cold Head"]
    ColdHead,
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum Plane {
    #[id = "axial"]
    #[name = "Axial"]
    Axial,
    #[id = "sagittal"]
    #[name = "Sagittal"]
    Sagittal,
    #[id = "coronal"]
    #[name = "Coronal"]
    Coronal,
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum Bore {
    #[id = "closed60"]
    #[name = "Closed 60 cm"]
    Closed60,
    #[id = "wide70"]
    #[name = "Wide 70 cm"]
    Wide70,
    #[id = "short"]
    #[name = "Short bore"]
    Short,
    #[id = "head"]
    #[name = "Head-only UHF"]
    Head,
    #[id = "open"]
    #[name = "Open low-field"]
    Open,
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum PitchMode {
    #[id = "protocol"]
    #[name = "Protocol"]
    Protocol,
    #[id = "keyboard"]
    #[name = "Keyboard"]
    Keyboard,
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum ResumeMode {
    #[id = "off"]
    #[name = "Off"]
    Off,
    #[id = "notes"]
    #[name = "Resume"]
    Notes,
    #[id = "song"]
    #[name = "Song"]
    Song,
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum IrPart {
    #[id = "inversion"]
    #[name = "Inversion"]
    Inversion,
    #[id = "readout"]
    #[name = "Readout"]
    Readout,
    #[id = "full"]
    #[name = "Full"]
    Full,
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum Division {
    #[id = "2bars"]
    #[name = "2 bars"]
    Bars2,
    #[id = "1bar"]
    #[name = "1 bar"]
    Bar,
    #[id = "1/2"]
    #[name = "1/2"]
    Half,
    #[id = "1/4."]
    #[name = "1/4 dot"]
    QuarterDot,
    #[id = "1/4"]
    #[name = "1/4"]
    Quarter,
    #[id = "1/8."]
    #[name = "1/8 dot"]
    EighthDot,
    #[id = "1/4t"]
    #[name = "1/4 T"]
    QuarterT,
    #[id = "1/8"]
    #[name = "1/8"]
    Eighth,
    #[id = "1/8t"]
    #[name = "1/8 T"]
    EighthT,
    #[id = "1/16"]
    #[name = "1/16"]
    Sixteenth,
    #[id = "1/16t"]
    #[name = "1/16 T"]
    SixteenthT,
    #[id = "1/32"]
    #[name = "1/32"]
    ThirtySecond,
}

impl Division {
    /// Length in quarter notes.
    pub fn beats(self) -> f32 {
        match self {
            Division::Bars2 => 8.0,
            Division::Bar => 4.0,
            Division::Half => 2.0,
            Division::QuarterDot => 1.5,
            Division::Quarter => 1.0,
            Division::EighthDot => 0.75,
            Division::QuarterT => 2.0 / 3.0,
            Division::Eighth => 0.5,
            Division::EighthT => 1.0 / 3.0,
            Division::Sixteenth => 0.25,
            Division::SixteenthT => 1.0 / 6.0,
            Division::ThirtySecond => 0.125,
        }
    }
}

#[derive(Params)]
pub struct KSpaceParams {
    #[persist = "editor-state-v3"]
    pub editor_state: Arc<EguiState>,

    // Protocol
    #[id = "seq"]
    pub seq: EnumParam<SeqParam>,
    #[id = "plane"]
    pub plane: EnumParam<Plane>,
    #[id = "tilt"]
    pub tilt: FloatParam,
    #[id = "rotate"]
    pub rotate: FloatParam,

    #[id = "pitch_mode"]
    pub pitch_mode: EnumParam<PitchMode>,
    #[id = "octave"]
    pub octave: IntParam,
    #[id = "tune"]
    pub tune: FloatParam,
    #[id = "tr"]
    pub tr: FloatParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "division"]
    pub division: EnumParam<Division>,
    #[id = "train"]
    pub train: FloatParam,
    #[id = "bandwidth"]
    pub bandwidth: FloatParam,
    #[id = "prep"]
    pub prep: FloatParam,
    #[id = "position"]
    pub position: FloatParam,
    #[id = "evolve"]
    pub evolve: FloatParam,
    #[id = "one_shot"]
    pub one_shot: BoolParam,
    #[id = "resume_mode"]
    pub resume: EnumParam<ResumeMode>,
    #[id = "ir_part"]
    pub ir_part: EnumParam<IrPart>,
    #[id = "ir_group"]
    pub ir_group: IntParam,

    // Layers
    #[id = "slice_on"]
    pub slice_on: BoolParam,
    #[id = "slice"]
    pub slice: FloatParam,
    #[id = "phase_on"]
    pub phase_on: BoolParam,
    #[id = "phase"]
    pub phase: FloatParam,
    #[id = "read_on"]
    pub read_on: BoolParam,
    #[id = "read"]
    pub read: FloatParam,
    #[id = "spoil_on"]
    pub spoil_on: BoolParam,
    #[id = "spoil"]
    pub spoil: FloatParam,
    #[id = "prep_on"]
    pub prep_on: BoolParam,
    #[id = "prep_lvl"]
    pub prep_lvl: FloatParam,

    // Coils
    #[id = "x_on"]
    pub x_on: BoolParam,
    #[id = "x"]
    pub x: FloatParam,
    #[id = "y_on"]
    pub y_on: BoolParam,
    #[id = "y"]
    pub y: FloatParam,
    #[id = "z_on"]
    pub z_on: BoolParam,
    #[id = "z"]
    pub z: FloatParam,

    // Scanner
    #[id = "field"]
    pub field: FloatParam,
    #[id = "bore"]
    pub bore: EnumParam<Bore>,
    #[id = "gradient"]
    pub gradient: FloatParam,
    #[id = "slew"]
    pub slew: FloatParam,
    #[id = "size"]
    pub size: FloatParam,
    #[id = "damping"]
    pub damping: FloatParam,
    #[id = "rattle"]
    pub rattle: FloatParam,

    // Room and output
    #[id = "listen"]
    pub listen: FloatParam,
    #[id = "room"]
    pub room: FloatParam,
    #[id = "width"]
    pub width: FloatParam,
    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "release"]
    pub release: FloatParam,
    #[id = "vel_sens"]
    pub vel_sens: FloatParam,
    #[id = "gain"]
    pub gain: FloatParam,
}

fn percent(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_unit(" %")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

fn level(name: &str) -> FloatParam {
    FloatParam::new(name, 1.0, FloatRange::Linear { min: 0.0, max: 1.5 })
        .with_unit(" %")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

fn time_ms(name: &str, default: f32) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed { min: 0.0, max: 2000.0, factor: FloatRange::skew_factor(-2.0) },
    )
    .with_unit(" ms")
    .with_value_to_string(formatters::v2s_f32_rounded(0))
}

impl Default for KSpaceParams {
    fn default() -> Self {
        Self {
            editor_state: EguiState::from_size(crate::editor::WIDTH, crate::editor::HEIGHT),

            seq: EnumParam::new("Sequence", SeqParam::Tse),
            plane: EnumParam::new("Plane", Plane::Axial),
            tilt: FloatParam::new("Slice Tilt", 0.0, FloatRange::Linear { min: -90.0, max: 90.0 })
                .with_unit("°")
                .with_value_to_string(formatters::v2s_f32_rounded(0)),
            rotate: FloatParam::new("In-plane Rotation", 0.0, FloatRange::Linear { min: -90.0, max: 90.0 })
                .with_unit("°")
                .with_value_to_string(formatters::v2s_f32_rounded(0)),

            pitch_mode: EnumParam::new("Pitch Source", PitchMode::Protocol),
            octave: IntParam::new("Octave", 0, IntRange::Linear { min: -3, max: 3 }),
            tune: FloatParam::new("Tune", 0.0, FloatRange::Linear { min: -12.0, max: 12.0 })
                .with_unit(" st")
                .with_value_to_string(formatters::v2s_f32_rounded(2)),
            tr: FloatParam::new(
                "Shot Period",
                1.0,
                FloatRange::Skewed { min: 0.1, max: 10.0, factor: FloatRange::skew_factor(-1.66) },
            )
            .with_unit(" x")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            sync: BoolParam::new("Tempo Sync", false),
            division: EnumParam::new("Sync Division", Division::Quarter),
            train: percent("Train Length", 0.5),
            bandwidth: percent("Bandwidth", 0.5),
            prep: percent("Prep Amount", 0.5),
            position: percent("Scan Position", 0.0),
            evolve: FloatParam::new(
                "Scan Speed",
                1.0,
                FloatRange::Skewed { min: 0.0, max: 32.0, factor: FloatRange::skew_factor(-2.0) },
            )
            .with_unit(" x")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),

            one_shot: BoolParam::new("One Shot", false),
            resume: EnumParam::new("Resume Scan", ResumeMode::Notes),
            ir_part: EnumParam::new("IR Part", IrPart::Full),
            ir_group: IntParam::new("IR Group Size", 6, IntRange::Linear { min: 1, max: 16 }),

            slice_on: BoolParam::new("Slice Layer", true),
            slice: level("Slice Level"),
            phase_on: BoolParam::new("Phase Layer", true),
            phase: level("Phase Level"),
            read_on: BoolParam::new("Readout Layer", true),
            read: level("Readout Level"),
            spoil_on: BoolParam::new("Spoiler Layer", true),
            spoil: level("Spoiler Level"),
            prep_on: BoolParam::new("Prep Layer", true),
            prep_lvl: level("Prep Level"),

            x_on: BoolParam::new("X Coil", true),
            x: level("X Coil Level"),
            y_on: BoolParam::new("Y Coil", true),
            y: level("Y Coil Level"),
            z_on: BoolParam::new("Z Coil", true),
            z: level("Z Coil Level"),

            field: FloatParam::new(
                "Field Strength",
                3.0,
                FloatRange::Skewed { min: 0.2, max: 11.7, factor: FloatRange::skew_factor(-1.0) },
            )
            .with_unit(" T")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            bore: EnumParam::new("Bore", Bore::Closed60),
            gradient: percent("Gradient Strength", 0.7),
            slew: FloatParam::new(
                "Slew Rate",
                150.0,
                FloatRange::Skewed { min: 10.0, max: 400.0, factor: FloatRange::skew_factor(-1.2) },
            )
            .with_unit(" T/m/s")
            .with_value_to_string(formatters::v2s_f32_rounded(0)),
            size: FloatParam::new(
                "Body Size",
                1.0,
                FloatRange::Skewed { min: 0.4, max: 2.5, factor: FloatRange::skew_factor(-0.75) },
            )
            .with_unit(" x")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            damping: percent("Damping", 0.5),
            rattle: percent("Rattle", 0.0),

            listen: percent("Listening Position", 0.3),
            room: percent("Room", 0.3),
            width: percent("Stereo Width", 0.7),
            attack: time_ms("Attack", 0.0),
            release: time_ms("Release", 30.0),
            vel_sens: percent("Velocity Sensitivity", 0.7),
            gain: FloatParam::new(
                "Output",
                1.0,
                FloatRange::Skewed {
                    min: util::db_to_gain(-36.0),
                    max: util::db_to_gain(12.0),
                    factor: FloatRange::gain_skew_factor(-36.0, 12.0),
                },
            )
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
        }
    }
}

impl KSpaceParams {
    /// The current values in the shape the engine wants them.
    pub fn snapshot(&self) -> engine::Params {
        let on = |b: &BoolParam, l: &FloatParam| if b.value() { l.value() } else { 0.0 };
        engine::Params {
            seq: Seq::from_index(self.seq.value().to_index()),
            plane: self.plane.value().to_index(),
            tilt: self.tilt.value(),
            rotate: self.rotate.value(),
            field: self.field.value(),
            bore: self.bore.value().to_index(),
            size: self.size.value(),
            damping: self.damping.value(),
            rattle: self.rattle.value(),
            gradient: self.gradient.value(),
            slew: self.slew.value(),
            keytrack: self.pitch_mode.value() == PitchMode::Keyboard,
            octave: self.octave.value(),
            tune: self.tune.value(),
            tr_mult: self.tr.value(),
            sync: self.sync.value(),
            sync_beats: self.division.value().beats(),
            train: self.train.value(),
            bandwidth: self.bandwidth.value(),
            prep: self.prep.value(),
            position: self.position.value(),
            evolve: self.evolve.value(),
            one_shot: self.one_shot.value(),
            resume: match self.resume.value() {
                ResumeMode::Off => engine::Resume::Off,
                ResumeMode::Notes => engine::Resume::Notes,
                ResumeMode::Song => engine::Resume::Song,
            },
            ir_part: match self.ir_part.value() {
                IrPart::Full => 0,
                IrPart::Inversion => 1,
                IrPart::Readout => 2,
            },
            group: self.ir_group.value() as u32,
            layers: [
                on(&self.slice_on, &self.slice),
                on(&self.phase_on, &self.phase),
                on(&self.read_on, &self.read),
                on(&self.spoil_on, &self.spoil),
                on(&self.prep_on, &self.prep_lvl),
            ],
            coils: [on(&self.x_on, &self.x), on(&self.y_on, &self.y), on(&self.z_on, &self.z)],
            listen: self.listen.value(),
            room: self.room.value(),
            width: self.width.value(),
            attack_ms: self.attack.value(),
            release_ms: self.release.value(),
            vel_sens: self.vel_sens.value(),
            gain: self.gain.value(),
        }
    }
}
