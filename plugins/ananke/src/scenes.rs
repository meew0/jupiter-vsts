//! Scenes: starting points that set the line and leave the mix, the output level and the pitch
//! of the resonator alone.

use nih_plug::prelude::ParamSetter;

use jupiter_common::gui::set_param as set;

use crate::dsp::curve::POINTS;
use crate::params::{AnankeParams, Division, LawParam, ModeParam, SpacingParam, StepsParam};

#[derive(Clone, Copy)]
pub struct Scene {
    pub name: &'static str,
    pub about: &'static str,
    pub mode: ModeParam,
    pub law: LawParam,
    pub shape: f32,
    pub reverse: bool,
    pub lo: f32,
    pub hi: f32,
    pub steps: StepsParam,
    pub spacing: SpacingParam,
    pub wrap: bool,
    pub root: i32,
    pub scale: i32,
    /// Milliseconds.
    pub distance: f32,
    pub sync: Option<Division>,
    pub anchor: Option<f32>,
    pub echo: f32,
    pub echo_sync: Option<Division>,
    pub feedback: f32,
    pub damping: f32,
    pub stereo: f32,
    pub stiffness: f32,
    /// For a drawn law: the curve at a position from 0 (20 Hz) to 1 (20 kHz).
    pub drawn: Option<fn(f32) -> f32>,
}

const BASE: Scene = Scene {
    name: "Whistler",
    about: "A click turns into a falling whistle, as lightning does on its way along the Earth's magnetic field.",
    mode: ModeParam::Path,
    law: LawParam::Whistler,
    shape: 0.5,
    reverse: false,
    lo: 300.0,
    hi: 9000.0,
    steps: StepsParam::Off,
    spacing: SpacingParam::Curve,
    wrap: false,
    root: 0,
    scale: 0,
    distance: 900.0,
    sync: None,
    anchor: None,
    echo: 500.0,
    echo_sync: None,
    feedback: 0.0,
    damping: 12000.0,
    stereo: 0.0,
    stiffness: 0.35,
    drawn: None,
};

pub const SCENES: &[Scene] = &[
    BASE,
    Scene { name: "Echo Train", about: "The whistle bounces between the hemispheres, and every hop spreads it once more.", lo: 400.0, hi: 8000.0, distance: 350.0, echo: 700.0, feedback: 0.62, damping: 8000.0, ..BASE },
    Scene { name: "Nose", about: "One frequency arrives first and both sides trail behind it: a whistler seen whole.", law: LawParam::Nose, shape: 0.55, lo: 200.0, hi: 14000.0, distance: 600.0, ..BASE },
    Scene { name: "Pulsar", about: "The sweep of a radio pulse through interstellar gas: a tight zap that lingers in the lows.", law: LawParam::Pulsar, lo: 120.0, hi: 8000.0, distance: 260.0, ..BASE },
    Scene {
        name: "Eighth-Note Dive",
        about: "A hit dives through the octaves at an even pace and reaches the bottom on the next eighth note.",
        law: LawParam::Even,
        lo: 45.0,
        hi: 12000.0,
        sync: Some(Division::D8),
        anchor: Some(55.0),
        ..BASE
    },
    Scene { name: "Culvert", about: "The pew of a long pipe: everything arrives together except what lies just above the cutoff.", law: LawParam::Pipe, shape: 0.4, lo: 80.0, hi: 12000.0, distance: 140.0, echo: 95.0, feedback: 0.4, damping: 7000.0, ..BASE },
    Scene { name: "Spring Tank", about: "Chirping repeats, lows first, as in a spring reverb.", law: LawParam::Spring, shape: 0.62, lo: 60.0, hi: 12000.0, distance: 42.0, echo: 36.0, feedback: 0.84, damping: 4200.0, ..BASE },
    Scene { name: "Swell", about: "Lows first, the way swell arrives from a distant storm.", law: LawParam::Swell, lo: 60.0, hi: 6000.0, distance: 700.0, ..BASE },
    Scene {
        name: "Strum",
        about: "A chord comes out as an arpeggio: every note of the scale a sixteenth after the one below it, in every octave.",
        law: LawParam::Even,
        reverse: true,
        steps: StepsParam::Scale,
        spacing: SpacingParam::Even,
        wrap: true,
        sync: Some(Division::D16),
        ..BASE
    },
    Scene {
        name: "Staircase",
        about: "One octave every sixteenth, from the top down.",
        law: LawParam::Even,
        lo: 55.0,
        hi: 14080.0,
        steps: StepsParam::Octaves,
        spacing: SpacingParam::Even,
        root: 9,
        sync: Some(Division::D16),
        ..BASE
    },
    Scene { name: "Shepard Fall", about: "Every octave sweeps at the same moment, so the fall never reaches the ground.", law: LawParam::Even, wrap: true, sync: Some(Division::D4), echo_sync: Some(Division::D4), feedback: 0.5, damping: 9000.0, ..BASE },
    Scene { name: "Two Shores", about: "The left ear stands at the source and the right ear far away.", lo: 150.0, hi: 10000.0, distance: 320.0, stereo: 0.8, ..BASE },
    Scene {
        name: "Hook",
        about: "A drawn curve: the middle arrives late, the ends at once. Draw over it.",
        law: LawParam::Drawn,
        distance: 450.0,
        drawn: Some(|x| (-((x - 0.5) / 0.16).powi(2)).exp()),
        ..BASE
    },
    Scene { name: "String", about: "A resonator with no stiffness at all: a plain plucked string, tuned by the keys.", mode: ModeParam::Resonator, lo: 100.0, hi: 12000.0, feedback: 0.72, damping: 7000.0, stiffness: 0.0, ..BASE },
    Scene { name: "Bar", about: "The whistler law closed into a loop is a stiff bar: the partials spread apart.", mode: ModeParam::Resonator, lo: 100.0, hi: 12000.0, feedback: 0.66, damping: 9000.0, stiffness: 0.62, ..BASE },
    Scene { name: "Bell", about: "Very stiff, long and bright.", mode: ModeParam::Resonator, law: LawParam::Pulsar, lo: 100.0, hi: 3200.0, feedback: 0.84, damping: 14000.0, stiffness: 0.88, ..BASE },
    Scene { name: "Hollow Reed", about: "The loop closed with the sign turned round: odd partials only.", mode: ModeParam::Resonator, lo: 100.0, hi: 12000.0, feedback: -0.6, damping: 5000.0, stiffness: 0.12, ..BASE },
    Scene { name: "Wide Gong", about: "A spring's curve in the loop, and each ear given a different stiffness.", mode: ModeParam::Resonator, law: LawParam::Spring, shape: 0.5, lo: 100.0, hi: 9000.0, feedback: 0.8, damping: 10000.0, stiffness: 0.7, stereo: 0.35, ..BASE },
];

impl Scene {
    pub fn points(&self) -> Option<Vec<f32>> {
        self.drawn.map(|f| (0..POINTS).map(|i| f(i as f32 / (POINTS - 1) as f32).clamp(0.0, 1.0)).collect())
    }

    pub fn apply(&self, p: &AnankeParams, setter: &ParamSetter) {
        set(setter, &p.mode, self.mode);
        set(setter, &p.law, self.law);
        set(setter, &p.shape, self.shape);
        set(setter, &p.reverse, self.reverse);
        set(setter, &p.lo, self.lo);
        set(setter, &p.hi, self.hi);
        set(setter, &p.steps, self.steps);
        set(setter, &p.spacing, self.spacing);
        set(setter, &p.wrap, self.wrap);
        set(setter, &p.root, self.root);
        set(setter, &p.scale, self.scale);
        set(setter, &p.distance, self.distance);
        set(setter, &p.sync, self.sync.is_some());
        if let Some(division) = self.sync {
            set(setter, &p.division, division);
        }
        set(setter, &p.anchor_on, self.anchor.is_some());
        if let Some(anchor) = self.anchor {
            set(setter, &p.anchor, anchor);
        }
        set(setter, &p.echo, self.echo);
        set(setter, &p.echo_sync, self.echo_sync.is_some());
        if let Some(division) = self.echo_sync {
            set(setter, &p.echo_division, division);
        }
        set(setter, &p.feedback, self.feedback);
        set(setter, &p.damping, self.damping);
        set(setter, &p.stereo, self.stereo);
        set(setter, &p.stiffness, self.stiffness);
        if let Some(points) = self.points() {
            *p.drawn.write() = points;
        }
    }

    /// Whether the parameters are still as this scene set them.
    pub fn matches(&self, p: &AnankeParams) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() <= 1e-3 * a.abs().max(b.abs()).max(1.0);
        p.mode.value() == self.mode
            && p.law.value() == self.law
            && near(p.shape.value(), self.shape)
            && p.reverse.value() == self.reverse
            && near(p.lo.value(), self.lo)
            && near(p.hi.value(), self.hi)
            && p.steps.value() == self.steps
            && p.spacing.value() == self.spacing
            && p.wrap.value() == self.wrap
            && p.root.value() == self.root
            && p.scale.value() == self.scale
            && p.sync.value() == self.sync.is_some()
            && match self.sync {
                Some(division) => p.division.value() == division,
                None => near(p.distance.value(), self.distance),
            }
            && p.anchor_on.value() == self.anchor.is_some()
            && self.anchor.map(|a| near(p.anchor.value(), a)).unwrap_or(true)
            && p.echo_sync.value() == self.echo_sync.is_some()
            && match self.echo_sync {
                Some(division) => p.echo_division.value() == division,
                None => near(p.echo.value(), self.echo),
            }
            && near(p.feedback.value(), self.feedback)
            && near(p.damping.value(), self.damping)
            && near(p.stereo.value(), self.stereo)
            && near(p.stiffness.value(), self.stiffness)
            && self.points().map(|points| *p.drawn.read() == points).unwrap_or(true)
    }
}
