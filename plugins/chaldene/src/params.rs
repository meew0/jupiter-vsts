//! Host-visible parameters and the part of the state that is saved alongside them.

use std::sync::Arc;

use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::analysis::embed::NUM_LAYERS;
use crate::analysis::DEFAULT_ROOT;

pub const MAX_NODES: usize = 16;

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Static,
    Orbit,
    Path,
    Drift,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum PathDir {
    Forward,
    Bounce,
    Loop,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Division {
    #[name = "1/16"]
    Sixteenth,
    #[name = "1/8"]
    Eighth,
    #[name = "1/4"]
    Quarter,
    #[name = "1/2"]
    Half,
    #[name = "1 bar"]
    Bar1,
    #[name = "2 bars"]
    Bar2,
    #[name = "4 bars"]
    Bar4,
    #[name = "8 bars"]
    Bar8,
    #[name = "16 bars"]
    Bar16,
}

impl Division {
    pub fn beats(self) -> f32 {
        match self {
            Division::Sixteenth => 0.25,
            Division::Eighth => 0.5,
            Division::Quarter => 1.0,
            Division::Half => 2.0,
            Division::Bar1 => 4.0,
            Division::Bar2 => 8.0,
            Division::Bar4 => 16.0,
            Division::Bar8 => 32.0,
            Division::Bar16 => 64.0,
        }
    }
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quality {
    Crisp,
    Lofi,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum FilterType {
    #[name = "Low pass"]
    Low,
    #[name = "Band pass"]
    Band,
    #[name = "High pass"]
    High,
}

#[derive(Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlideTarget {
    Off,
    Tilt,
    Texture,
    Stretch,
    Bloom,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct LayerCfg {
    pub path: String,
    /// Root note as a fractional MIDI note; `None` follows the detected pitch.
    pub root: Option<f32>,
    pub mute: bool,
    /// The section of the sample that is played, as fractions of its length.
    pub region: [f32; 2],
}

impl Default for LayerCfg {
    fn default() -> Self {
        Self { path: String::new(), root: None, mute: false, region: [0.0, 1.0] }
    }
}

/// State that is saved with the project but is not an automatable parameter.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Patch {
    pub layers: [LayerCfg; NUM_LAYERS],
    /// Path nodes in map coordinates (0..1 on both axes).
    pub nodes: Vec<[f32; 2]>,
    pub click_to_play: bool,
    pub show_threads: bool,
    /// The first layer holds the built-in sound (until it is cleared or given a file).
    pub first_light: bool,
}

impl Patch {
    /// Brings values from a damaged or hand-edited state back into range.
    pub fn sanitize(&mut self) {
        self.nodes.retain(|n| n[0].is_finite() && n[1].is_finite());
        self.nodes.truncate(MAX_NODES);
        for n in self.nodes.iter_mut() {
            *n = [n[0].clamp(0.0, 1.0), n[1].clamp(0.0, 1.0)];
        }
        if self.nodes.len() < 2 {
            self.nodes = Patch::default().nodes;
        }
        for l in self.layers.iter_mut() {
            l.root = l.root.filter(|r| r.is_finite()).map(|r| r.clamp(0.0, 127.0));
            let [a, b] = l.region;
            l.region = if a.is_finite() && b.is_finite() && b > a { [a.clamp(0.0, 1.0), b.clamp(0.0, 1.0)] } else { [0.0, 1.0] };
        }
    }
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            layers: Default::default(),
            nodes: vec![[0.22, 0.3], [0.5, 0.72], [0.78, 0.34], [0.52, 0.2]],
            click_to_play: true,
            show_threads: true,
            first_light: true,
        }
    }
}

#[derive(Params)]
pub struct ChaldeneParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    #[persist = "patch"]
    pub patch: Arc<RwLock<Patch>>,

    #[id = "cursor_x"]
    pub cursor_x: FloatParam,
    #[id = "cursor_y"]
    pub cursor_y: FloatParam,
    #[id = "mode"]
    pub mode: EnumParam<Mode>,
    #[id = "spread"]
    pub spread: FloatParam,
    #[id = "wander"]
    pub wander: FloatParam,
    #[id = "hold"]
    pub hold: BoolParam,
    #[id = "fuse"]
    pub fuse: FloatParam,

    #[id = "start"]
    pub start: FloatParam,

    #[id = "orbit_radius"]
    pub orbit_radius: FloatParam,
    #[id = "orbit_rate"]
    pub orbit_rate: FloatParam,
    #[id = "orbit_shape"]
    pub orbit_shape: FloatParam,

    #[id = "path_speed"]
    pub path_speed: FloatParam,
    #[id = "path_sync"]
    pub path_sync: BoolParam,
    #[id = "path_div"]
    pub path_div: EnumParam<Division>,
    #[id = "path_dir"]
    pub path_dir: EnumParam<PathDir>,
    #[id = "path_curve"]
    pub path_curve: FloatParam,

    #[id = "drift_force"]
    pub drift_force: FloatParam,
    #[id = "drift_rate"]
    pub drift_rate: FloatParam,

    #[id = "quality"]
    pub quality: EnumParam<Quality>,
    #[id = "octave"]
    pub octave: IntParam,
    #[id = "semi"]
    pub semi: IntParam,
    #[id = "fine"]
    pub fine: FloatParam,
    #[id = "bend_range"]
    pub bend_range: IntParam,
    #[id = "slide_target"]
    pub slide_target: EnumParam<SlideTarget>,
    #[id = "slide_amount"]
    pub slide_amount: FloatParam,

    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "decay"]
    pub decay: FloatParam,
    #[id = "sustain"]
    pub sustain: FloatParam,
    #[id = "release"]
    pub release: FloatParam,

    #[id = "texture"]
    pub texture: FloatParam,
    #[id = "tilt"]
    pub tilt: FloatParam,
    #[id = "flutter"]
    pub flutter: FloatParam,
    #[id = "stretch"]
    pub stretch: FloatParam,
    #[id = "bloom"]
    pub bloom: FloatParam,
    #[id = "width"]
    pub width: FloatParam,

    #[id = "sat_mix"]
    pub sat_mix: FloatParam,
    #[id = "sat_drive"]
    pub sat_drive: FloatParam,
    #[id = "sat_colour"]
    pub sat_colour: FloatParam,

    #[id = "filter_type"]
    pub filter_type: EnumParam<FilterType>,
    #[id = "filter_freq"]
    pub filter_freq: FloatParam,
    #[id = "filter_res"]
    pub filter_res: FloatParam,

    #[id = "verb_mix"]
    pub verb_mix: FloatParam,
    #[id = "verb_size"]
    pub verb_size: FloatParam,
    #[id = "verb_decay"]
    pub verb_decay: FloatParam,
    #[id = "verb_tone"]
    pub verb_tone: FloatParam,
    #[id = "verb_mod"]
    pub verb_mod: FloatParam,

    #[id = "even"]
    pub even: FloatParam,
    #[id = "glue"]
    pub glue: FloatParam,
    #[id = "gain"]
    pub gain: FloatParam,

    #[id = "scatter"]
    pub scatter: FloatParam,
    #[id = "mingle"]
    pub mingle: FloatParam,

    #[id = "level_a"]
    pub level_a: FloatParam,
    #[id = "level_b"]
    pub level_b: FloatParam,
    #[id = "level_c"]
    pub level_c: FloatParam,
    #[id = "level_d"]
    pub level_d: FloatParam,
}

fn unit(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
        .with_unit(" %")
}

fn bipolar(name: &str) -> FloatParam {
    FloatParam::new(name, 0.0, FloatRange::Linear { min: -1.0, max: 1.0 })
        .with_value_to_string(Arc::new(|v| format!("{:+.0}", v * 100.0)))
        .with_string_to_value(Arc::new(|s| s.trim().trim_end_matches('%').trim().parse::<f32>().ok().map(|v| v / 100.0)))
}

fn seconds(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(Arc::new(|v| if v < 1.0 { format!("{:.0} ms", v * 1000.0) } else { format!("{v:.2} s") }))
        .with_string_to_value(Arc::new(|s| {
            let s = s.trim().to_lowercase();
            if let Some(ms) = s.strip_suffix("ms") {
                ms.trim().parse::<f32>().ok().map(|v| v / 1000.0)
            } else {
                s.trim_end_matches('s').trim().parse::<f32>().ok()
            }
        }))
}

fn hz(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(Arc::new(|v| if v >= 1000.0 { format!("{:.2} kHz", v / 1000.0) } else if v >= 10.0 { format!("{v:.0} Hz") } else { format!("{v:.2} Hz") }))
        .with_string_to_value(Arc::new(|s| {
            let s = s.trim().to_lowercase();
            if let Some(k) = s.strip_suffix("khz") {
                k.trim().parse::<f32>().ok().map(|v| v * 1000.0)
            } else {
                s.trim_end_matches("hz").trim().parse::<f32>().ok()
            }
        }))
}

impl Default for ChaldeneParams {
    fn default() -> Self {
        Self {
            editor_state: EguiState::from_size(crate::gui::WIDTH, crate::gui::HEIGHT),
            patch: Arc::new(RwLock::new(Patch::default())),

            cursor_x: FloatParam::new("Cursor X", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_value_to_string(formatters::v2s_f32_rounded(3)),
            cursor_y: FloatParam::new("Cursor Y", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_value_to_string(formatters::v2s_f32_rounded(3)),
            mode: EnumParam::new("Mode", Mode::Static),
            spread: FloatParam::new("Spread", 4.0, FloatRange::Linear { min: 0.0, max: 20.0 })
                .with_value_to_string(formatters::v2s_f32_rounded(1)),
            wander: unit("Wander", 0.0),
            hold: BoolParam::new("Hold", false),
            fuse: unit("Fuse", 0.0),

            start: unit("Start Point", 0.0),

            orbit_radius: unit("Orbit Radius", 0.25),
            orbit_rate: hz("Orbit Rate", 0.25, 0.01, 12.0),
            orbit_shape: bipolar("Orbit Shape"),

            path_speed: hz("Path Speed", 0.25, 0.01, 12.0),
            path_sync: BoolParam::new("Path Sync", false),
            path_div: EnumParam::new("Path Length", Division::Bar1),
            path_dir: EnumParam::new("Path Direction", PathDir::Loop),
            path_curve: unit("Path Curve", 0.6),

            drift_force: unit("Drift Force", 0.35),
            drift_rate: FloatParam::new("Drift Rate", 0.5, FloatRange::Linear { min: -2.0, max: 2.0 })
                .with_value_to_string(Arc::new(|v| format!("{v:+.2}x")))
                .with_string_to_value(Arc::new(|s| s.trim().trim_end_matches('x').trim().parse().ok())),

            quality: EnumParam::new("Quality", Quality::Crisp),
            octave: IntParam::new("Octave", 0, IntRange::Linear { min: -4, max: 4 }),
            semi: IntParam::new("Semitone", 0, IntRange::Linear { min: -12, max: 12 }),
            fine: FloatParam::new("Fine", 0.0, FloatRange::Linear { min: -100.0, max: 100.0 })
                .with_value_to_string(Arc::new(|v| format!("{v:+.0} ct")))
                .with_string_to_value(Arc::new(|s| s.trim().trim_end_matches("ct").trim().parse().ok())),
            bend_range: IntParam::new("Bend Range", 2, IntRange::Linear { min: 0, max: 24 }).with_unit(" st"),
            slide_target: EnumParam::new("Slide Target", SlideTarget::Tilt),
            slide_amount: unit("Slide Amount", 0.6),

            attack: seconds("Attack", 0.03, 0.001, 10.0),
            decay: seconds("Decay", 0.6, 0.005, 10.0),
            sustain: unit("Sustain", 0.85),
            release: seconds("Release", 0.9, 0.005, 20.0),

            texture: unit("Texture", 0.5),
            tilt: bipolar("Tilt"),
            flutter: unit("Flutter", 0.15),
            stretch: bipolar("Stretch"),
            bloom: bipolar("Bloom"),
            width: FloatParam::new("Width", 1.0, FloatRange::Linear { min: 0.0, max: 2.0 })
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage())
                .with_unit(" %"),

            sat_mix: unit("Saturation Mix", 0.0),
            sat_drive: unit("Saturation Drive", 0.4),
            sat_colour: unit("Saturation Colour", 0.3),

            filter_type: EnumParam::new("Filter Type", FilterType::Low),
            filter_freq: hz("Filter Frequency", 20000.0, 20.0, 20000.0),
            filter_res: unit("Filter Resonance", 0.1),

            verb_mix: unit("Reverb Mix", 0.25),
            verb_size: unit("Reverb Size", 0.6),
            verb_decay: unit("Reverb Decay", 0.55),
            verb_tone: unit("Reverb Tone", 0.55),
            verb_mod: unit("Reverb Mod", 0.3),

            even: unit("Even", 0.25),
            glue: unit("Glue", 0.0),
            gain: FloatParam::new(
                "Gain",
                util::db_to_gain(-6.0),
                FloatRange::Skewed { min: util::db_to_gain(-48.0), max: util::db_to_gain(12.0), factor: FloatRange::gain_skew_factor(-48.0, 12.0) },
            )
            .with_smoother(SmoothingStyle::Logarithmic(30.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),

            scatter: unit("Map Scatter", crate::analysis::embed::DEFAULT_SCATTER),
            mingle: unit("Map Mingle", 0.0),

            level_a: unit("Level A", 0.8),
            level_b: unit("Level B", 0.8),
            level_c: unit("Level C", 0.8),
            level_d: unit("Level D", 0.8),
        }
    }
}

impl ChaldeneParams {
    pub fn level(&self, i: usize) -> &FloatParam {
        [&self.level_a, &self.level_b, &self.level_c, &self.level_d][i]
    }
}

/// Settings the engine needs that live in the patch rather than in parameters.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EngineCfg {
    pub root: [f32; NUM_LAYERS],
    pub mute: [bool; NUM_LAYERS],
    pub region: [[f32; 2]; NUM_LAYERS],
    pub nodes: [[f32; 2]; MAX_NODES],
    pub n_nodes: usize,
}

impl Default for EngineCfg {
    fn default() -> Self {
        Self { root: [DEFAULT_ROOT; NUM_LAYERS], mute: [false; NUM_LAYERS], region: [[0.0, 1.0]; NUM_LAYERS], nodes: [[0.5; 2]; MAX_NODES], n_nodes: 0 }
    }
}

/// A snapshot of the parameter values for one block of audio.
#[derive(Clone, Copy)]
pub struct BlockParams {
    pub cursor: [f32; 2],
    pub mode: Mode,
    pub spread: f32,
    pub wander: f32,
    pub hold: bool,
    pub fuse: f32,
    pub start: f32,
    pub orbit_radius: f32,
    pub orbit_rate: f32,
    pub orbit_shape: f32,
    pub path_speed: f32,
    pub path_sync: bool,
    pub path_beats: f32,
    pub path_dir: PathDir,
    pub path_curve: f32,
    pub drift_force: f32,
    pub drift_rate: f32,
    pub lofi: bool,
    pub transpose: f32,
    pub bend_range: f32,
    pub slide_target: SlideTarget,
    pub slide_amount: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub texture: f32,
    pub tilt: f32,
    pub flutter: f32,
    pub stretch: f32,
    pub bloom: f32,
    pub width: f32,
    pub sat_mix: f32,
    pub sat_drive: f32,
    pub sat_colour: f32,
    pub filter_type: FilterType,
    pub filter_freq: f32,
    pub filter_res: f32,
    pub verb_mix: f32,
    pub verb_size: f32,
    pub verb_decay: f32,
    pub verb_tone: f32,
    pub verb_mod: f32,
    pub even: f32,
    pub glue: f32,
    pub level: [f32; NUM_LAYERS],
    pub tempo: f32,
}

impl ChaldeneParams {
    pub fn snapshot(&self, tempo: f32) -> BlockParams {
        BlockParams {
            cursor: [self.cursor_x.value(), self.cursor_y.value()],
            mode: self.mode.value(),
            spread: self.spread.value(),
            wander: self.wander.value(),
            hold: self.hold.value(),
            fuse: self.fuse.value(),
            start: self.start.value(),
            orbit_radius: self.orbit_radius.value(),
            orbit_rate: self.orbit_rate.value(),
            orbit_shape: self.orbit_shape.value(),
            path_speed: self.path_speed.value(),
            path_sync: self.path_sync.value(),
            path_beats: self.path_div.value().beats(),
            path_dir: self.path_dir.value(),
            path_curve: self.path_curve.value(),
            drift_force: self.drift_force.value(),
            drift_rate: self.drift_rate.value(),
            lofi: self.quality.value() == Quality::Lofi,
            transpose: self.octave.value() as f32 * 12.0 + self.semi.value() as f32 + self.fine.value() / 100.0,
            bend_range: self.bend_range.value() as f32,
            slide_target: self.slide_target.value(),
            slide_amount: self.slide_amount.value(),
            attack: self.attack.value(),
            decay: self.decay.value(),
            sustain: self.sustain.value(),
            release: self.release.value(),
            texture: self.texture.value(),
            tilt: self.tilt.value(),
            flutter: self.flutter.value(),
            stretch: self.stretch.value(),
            bloom: self.bloom.value(),
            width: self.width.value(),
            sat_mix: self.sat_mix.value(),
            sat_drive: self.sat_drive.value(),
            sat_colour: self.sat_colour.value(),
            filter_type: self.filter_type.value(),
            filter_freq: self.filter_freq.value(),
            filter_res: self.filter_res.value(),
            verb_mix: self.verb_mix.value(),
            verb_size: self.verb_size.value(),
            verb_decay: self.verb_decay.value(),
            verb_tone: self.verb_tone.value(),
            verb_mod: self.verb_mod.value(),
            even: self.even.value(),
            glue: self.glue.value(),
            level: [self.level_a.value(), self.level_b.value(), self.level_c.value(), self.level_d.value()],
            tempo,
        }
    }
}
