//! Styles: starting points that set how the sound is treated and leave the key, the map, the
//! range and the tuning alone.

use nih_plug::prelude::{Param, ParamSetter};

use crate::params::{Body, IsonoeParams, Leftover, Quality, Shift};

#[derive(Clone, Copy)]
pub struct Style {
    pub name: &'static str,
    pub about: &'static str,
    pub shift: Shift,
    pub quality: Quality,
    pub feel: f32,
    pub threshold: f32,
    pub glide: f32,
    pub purify: f32,
    pub focus: f32,
    pub onset: f32,
    pub leftover: Leftover,
    pub body: Body,
    pub resonance: f32,
    pub decay: f32,
    pub damping: f32,
    pub tone: f32,
    pub spread: f32,
    pub morph: f32,
    pub gate: Option<f32>,
}

const BASE: Style = Style {
    name: "Clear",
    about: "Every partial moves to the nearest note of the key. The place to start.",
    shift: Shift::Partials,
    quality: Quality::Detailed,
    feel: 0.0,
    threshold: 0.0,
    glide: 0.0,
    purify: 0.5,
    focus: 0.0,
    onset: 0.0,
    leftover: Leftover::Keep,
    body: Body::Modal,
    resonance: 0.0,
    decay: 0.8,
    damping: 0.5,
    tone: 0.0,
    spread: 0.3,
    morph: 0.0,
    gate: None,
};

pub const STYLES: &[Style] = &[
    BASE,
    Style {
        name: "Natural",
        about: "Whole notes move together and keep their timbre; vibrato, attacks and noise are left alone.",
        shift: Shift::Notes,
        feel: 0.4,
        glide: 35.0,
        onset: 25.0,
        ..BASE
    },
    Style {
        name: "Glass",
        about: "Only the tuned partials remain, with a ringing halo around them.",
        purify: 0.85,
        resonance: 0.35,
        decay: 1.6,
        damping: 0.65,
        tone: 0.15,
        spread: 0.5,
        ..BASE
    },
    Style {
        name: "Tuned drums",
        about: "Hits and noise excite resonators on the key; the gate keeps the rings as short as the hits.",
        quality: Quality::Tight,
        resonance: 0.6,
        decay: 0.45,
        damping: 0.35,
        morph: 0.3,
        gate: Some(-52.0),
        ..BASE
    },
    Style {
        name: "Bloom",
        about: "A long wash of resonance in key behind the tuned signal.",
        resonance: 0.55,
        decay: 4.5,
        damping: 0.6,
        spread: 0.7,
        ..BASE
    },
    Style {
        name: "Strings",
        about: "Sympathetic strings tuned to the key. No latency.",
        shift: Shift::Off,
        body: Body::String,
        resonance: 0.6,
        decay: 2.5,
        damping: 0.5,
        tone: -0.1,
        spread: 0.5,
        ..BASE
    },
    Style {
        name: "Chimes",
        about: "Nothing but resonators: any sound becomes bells in key. No latency.",
        shift: Shift::Off,
        resonance: 1.0,
        decay: 3.0,
        damping: 0.8,
        tone: 0.2,
        spread: 0.8,
        ..BASE
    },
    Style {
        name: "Electric",
        about: "A handful of pure tones stand in for the sound. Synthetic and hard-tuned.",
        purify: 1.0,
        focus: 0.55,
        quality: Quality::Even,
        ..BASE
    },
    Style {
        name: "Imprint",
        about: "The source keeps its own loudness and shape; only its colour is pulled into key.",
        resonance: 0.7,
        decay: 1.2,
        morph: 0.75,
        ..BASE
    },
    Style {
        name: "Gentle",
        about: "Sounds that are nearly in tune are left alone; the rest slide into place.",
        shift: Shift::Notes,
        quality: Quality::Deep,
        threshold: 18.0,
        feel: 0.6,
        glide: 80.0,
        onset: 30.0,
        ..BASE
    },
];

fn set<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

impl Style {
    pub fn apply(&self, p: &IsonoeParams, setter: &ParamSetter) {
        set(setter, &p.shift, self.shift);
        set(setter, &p.quality, self.quality);
        set(setter, &p.feel, self.feel);
        set(setter, &p.threshold, self.threshold);
        set(setter, &p.glide, self.glide);
        set(setter, &p.purify, self.purify);
        set(setter, &p.focus, self.focus);
        set(setter, &p.onset, self.onset);
        set(setter, &p.leftover, self.leftover);
        set(setter, &p.body, self.body);
        set(setter, &p.resonance, self.resonance);
        set(setter, &p.decay, self.decay);
        set(setter, &p.damping, self.damping);
        set(setter, &p.tone, self.tone);
        set(setter, &p.spread, self.spread);
        set(setter, &p.morph, self.morph);
        set(setter, &p.gate_on, self.gate.is_some());
        if let Some(db) = self.gate {
            set(setter, &p.gate, db);
        }
    }

    /// Whether the parameters are (still) what this style set them to.
    pub fn matches(&self, p: &IsonoeParams) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() <= 1e-3 * (1.0 + b.abs());
        p.shift.value() == self.shift
            && p.quality.value() == self.quality
            && near(p.feel.value(), self.feel)
            && near(p.threshold.value(), self.threshold)
            && near(p.glide.value(), self.glide)
            && near(p.purify.value(), self.purify)
            && near(p.focus.value(), self.focus)
            && near(p.onset.value(), self.onset)
            && p.leftover.value() == self.leftover
            && p.body.value() == self.body
            && near(p.resonance.value(), self.resonance)
            && near(p.decay.value(), self.decay)
            && near(p.damping.value(), self.damping)
            && near(p.tone.value(), self.tone)
            && near(p.spread.value(), self.spread)
            && near(p.morph.value(), self.morph)
            && p.gate_on.value() == self.gate.is_some()
            && self.gate.map(|db| near(p.gate.value(), db)).unwrap_or(true)
    }
}
