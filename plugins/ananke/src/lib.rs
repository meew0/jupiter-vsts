//! Ananke: a dispersion line. Sound is sent through a medium in which every frequency travels
//! at its own speed, so that a click arrives as a sweep; closed into a loop, the same line is a
//! resonator whose partials are set by the curve.

// The VST3 export macro trips this lint from inside nih-plug.
#![allow(semicolon_in_expressions_from_non_local_macros)]

pub mod dsp;
pub mod gui;
pub mod params;
pub mod scenes;
pub mod shared;

use std::num::NonZeroU32;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use nih_plug::prelude::*;

use dsp::curve::{Curve, POINTS};
use dsp::{Engine, LATENCY};
use params::{AnankeParams, MidiState};
use shared::Shared;

pub struct Ananke {
    params: Arc<AnankeParams>,
    shared: Arc<Shared>,
    engine: Option<Engine>,
    midi: MidiState,
    /// The drawn curve as last read; the editor may be writing it while audio runs.
    drawn: [f32; POINTS],
    /// Stands in for the right channel when the plugin runs in mono.
    spare: Vec<f32>,
    /// With ANANKE_TEST_SIGNAL set, a built-in signal replaces the input: handy for looking at
    /// the standalone build without wiring anything up.
    test: Option<TestSignal>,
}

/// A click twice a second, and now and then a short chord.
struct TestSignal {
    time: u64,
    /// Notes to hold down, from ANANKE_TEST_NOTES (as in "48,55").
    notes: Vec<u8>,
    sent: bool,
}

impl TestSignal {
    fn next(&mut self, sr: f32) -> f32 {
        let period = (0.5 * sr) as u64;
        let at = self.time % period;
        let beat = self.time / period;
        self.time += 1;
        let mut v = if at < 3 { 0.9 } else { 0.0 };
        if beat % 4 == 2 && (at as f32) < 0.06 * sr {
            let t = at as f32 / sr;
            let fade = (t / 0.004).min(1.0) * ((0.06 - t) / 0.01).min(1.0);
            for note in [57.0f32, 61.0, 64.0, 69.0] {
                v += (std::f32::consts::TAU * 440.0 * ((note - 69.0) / 12.0).exp2() * t).sin() * 0.16 * fade;
            }
        }
        v
    }
}

impl Default for Ananke {
    fn default() -> Self {
        let test = std::env::var_os("ANANKE_TEST_SIGNAL").map(|_| TestSignal { time: 0, notes: std::env::var("ANANKE_TEST_NOTES").unwrap_or_default().split(',').filter_map(|n| n.trim().parse().ok()).collect(), sent: false });
        Self { params: Arc::new(AnankeParams::default()), shared: Arc::new(Shared::default()), engine: None, midi: MidiState::default(), drawn: Curve::default().drawn, spare: Vec::new(), test }
    }
}

impl Ananke {
    fn handle(&mut self, event: NoteEvent<()>) {
        match event {
            NoteEvent::NoteOn { note, .. } => self.midi.note_on(note),
            NoteEvent::NoteOff { note, .. } | NoteEvent::Choke { note, .. } => self.midi.note_off(note),
            _ => {}
        }
    }
}

impl Plugin for Ananke {
    const NAME: &'static str = "Ananke";
    const VENDOR: &'static str = "Ananke";
    const URL: &'static str = "https://example.com/ananke";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout { main_input_channels: NonZeroU32::new(2), main_output_channels: NonZeroU32::new(2), ..AudioIOLayout::const_default() },
        AudioIOLayout { main_input_channels: NonZeroU32::new(1), main_output_channels: NonZeroU32::new(1), ..AudioIOLayout::const_default() },
    ];

    const MIDI_INPUT: MidiConfig = MidiConfig::Basic;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        gui::create(self.params.clone(), self.shared.clone())
    }

    fn initialize(&mut self, _layout: &AudioIOLayout, config: &BufferConfig, context: &mut impl InitContext<Self>) -> bool {
        if self.engine.as_ref().map(|e| e.sample_rate() != config.sample_rate).unwrap_or(true) {
            self.engine = Some(Engine::new(config.sample_rate));
        }
        let engine = self.engine.as_mut().unwrap();
        // A render must not depend on how quickly the kernels happen to be designed.
        engine.offline = config.process_mode == ProcessMode::Offline;
        if let Some(drawn) = self.params.drawn_points() {
            self.drawn = drawn;
        }
        engine.prime(&self.params.settings(&self.midi, self.shared.tempo(), &self.drawn));
        self.spare = vec![0.0; config.max_buffer_size as usize];
        self.shared.sample_rate.store(config.sample_rate as u32, Ordering::Relaxed);
        context.set_latency_samples(LATENCY as u32);
        true
    }

    fn reset(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            engine.reset();
        }
        self.midi = MidiState::default();
    }

    fn process(&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>) -> ProcessStatus {
        if self.engine.is_none() {
            return ProcessStatus::Normal;
        }
        let n = buffer.samples();
        let watching = self.params.editor_state.is_open();
        let channels = buffer.as_slice();
        let (left, rest) = channels.split_at_mut(1);
        let left = &mut left[0][..n];
        let mono = rest.is_empty();
        if mono && self.spare.len() < n {
            return ProcessStatus::Normal;
        }
        if self.shared.panic.swap(false, Ordering::Relaxed) {
            self.engine.as_mut().unwrap().reset();
        }
        let tempo = context.transport().tempo.map(|t| t as f32).unwrap_or(120.0);
        self.shared.set_tempo(tempo);
        if let Some(drawn) = self.params.drawn_points() {
            self.drawn = drawn;
        }

        if let Some(test) = self.test.as_mut() {
            if !test.sent {
                test.sent = true;
                for i in 0..test.notes.len() {
                    self.midi.note_on(test.notes[i]);
                }
            }
            let sr = self.engine.as_ref().unwrap().sample_rate();
            for i in 0..n {
                left[i] = test.next(sr);
                if !mono {
                    rest[0][i] = left[i];
                }
            }
        }

        let mut pos = 0;
        let mut next = context.next_event();
        while pos < n {
            while let Some(event) = next {
                if event.timing() as usize > pos {
                    break;
                }
                self.handle(event);
                next = context.next_event();
            }
            let end = next.map(|e| (e.timing() as usize).min(n)).unwrap_or(n).max(pos + 1);

            let settings = self.params.settings(&self.midi, tempo, &self.drawn);
            let engine = self.engine.as_mut().unwrap();
            let shared = &self.shared;
            let tap = |l: &[f32], r: &[f32]| {
                if watching {
                    shared.push(l, r);
                }
            };
            if mono {
                let right = &mut self.spare[pos..end];
                right.copy_from_slice(&left[pos..end]);
                engine.process(&mut left[pos..end], right, &settings, tap);
            } else {
                engine.process(&mut left[pos..end], &mut rest[0][pos..end], &settings, tap);
            }
            if watching {
                shared.set_notes(&settings.notes[..settings.count]);
                shared.keys_down.store(self.midi.any_down(), Ordering::Relaxed);
            }
            pos = end;
        }
        while let Some(event) = next {
            self.handle(event);
            next = context.next_event();
        }
        self.shared.set_limiting(self.engine.as_ref().unwrap().limiting());
        // Echoes and resonators ring on after the input stops.
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Ananke {
    const CLAP_ID: &'static str = "org.ananke.ananke";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("A dispersion line: every frequency travels at its own speed");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::Delay, ClapFeature::Filter, ClapFeature::Stereo, ClapFeature::Mono];
}

#[cfg(feature = "vst3")]
impl Vst3Plugin for Ananke {
    const VST3_CLASS_ID: [u8; 16] = *b"AnankeDispersion";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Delay, Vst3SubCategory::Filter];
}

nih_export_clap!(Ananke);
#[cfg(feature = "vst3")]
nih_export_vst3!(Ananke);
