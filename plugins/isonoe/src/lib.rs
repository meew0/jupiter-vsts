//! Isonoe: a pitch remapper. Whatever comes in, pitched or not, is pulled onto the notes of a
//! key, a chord played over MIDI, or a map drawn by hand.

// The VST3 export macro trips this lint from inside nih-plug.
#![allow(semicolon_in_expressions_from_non_local_macros)]

pub mod dsp;
pub mod gui;
pub mod params;
pub mod scales;
pub mod shared;
pub mod styles;

use std::num::NonZeroU32;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use nih_plug::prelude::*;

use dsp::Chain;
use params::{IsonoeParams, MidiState};
use shared::Shared;

pub struct Isonoe {
    params: Arc<IsonoeParams>,
    shared: Arc<Shared>,
    chain: Option<Chain>,
    midi: MidiState,
    latency: u32,
    /// Stands in for the right channel when the plugin runs in mono.
    spare: Vec<f32>,
    /// With ISONOE_TEST_SIGNAL set, a built-in signal replaces the input: handy for looking at
    /// the standalone build without wiring anything up.
    test: Option<TestSignal>,
}

/// A few out-of-tune saw notes over a bed of noise, with a noise burst twice a second.
struct TestSignal {
    phases: [f32; 4],
    seed: u32,
    time: f32,
    /// Notes to hold down, from ISONOE_TEST_NOTES (as in "48,55").
    notes: scales::NoteSet,
}

impl TestSignal {
    fn next(&mut self, sr: f32) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (self.seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
        self.time += 1.0 / sr;
        let mut v = noise * (0.02 + 0.25 * (-(self.time % 0.5) * 30.0).exp());
        for (i, note) in [45.3f32, 57.4, 61.5, 66.7].iter().enumerate() {
            let wobble = 0.2 * (self.time * (3.0 + i as f32)).sin();
            self.phases[i] = (self.phases[i] + 440.0 * ((note + wobble - 69.0) / 12.0).exp2() / sr).fract();
            v += (self.phases[i] * 2.0 - 1.0) * 0.07;
        }
        v
    }
}

impl Default for Isonoe {
    fn default() -> Self {
        Self { params: Arc::new(IsonoeParams::default()), shared: Arc::new(Shared::default()), chain: None, midi: MidiState::default(), latency: u32::MAX, spare: Vec::new(), test: std::env::var_os("ISONOE_TEST_SIGNAL").map(|_| {
            let mut notes = scales::NoteSet::default();
            for n in std::env::var("ISONOE_TEST_NOTES").unwrap_or_default().split(',').filter_map(|n| n.trim().parse().ok()) {
                notes.set(n, true);
            }
            TestSignal { phases: [0.0; 4], seed: 1, time: 0.0, notes }
        }) }
    }
}

impl Isonoe {
    fn handle(&mut self, event: NoteEvent<()>) {
        match event {
            NoteEvent::NoteOn { note, .. } => self.midi.note_on(note),
            NoteEvent::NoteOff { note, .. } | NoteEvent::Choke { note, .. } => self.midi.note_off(note),
            // All notes off.
            NoteEvent::MidiCC { cc: 123, .. } => self.midi = MidiState::default(),
            _ => {}
        }
    }
}

impl Plugin for Isonoe {
    const NAME: &'static str = "Isonoe";
    const VENDOR: &'static str = "Isonoe";
    const URL: &'static str = "https://example.com/isonoe";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout { main_input_channels: NonZeroU32::new(2), main_output_channels: NonZeroU32::new(2), ..AudioIOLayout::const_default() },
        AudioIOLayout { main_input_channels: NonZeroU32::new(1), main_output_channels: NonZeroU32::new(1), ..AudioIOLayout::const_default() },
    ];

    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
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
        if self.chain.as_ref().map(|c| c.sample_rate() != config.sample_rate).unwrap_or(true) {
            self.chain = Some(Chain::new(config.sample_rate));
        }
        self.spare = vec![0.0; config.max_buffer_size as usize];
        self.shared.sample_rate.store(config.sample_rate as u32, Ordering::Relaxed);
        let latency = self.chain.as_ref().unwrap().latency(&self.params.settings(&self.midi));
        self.latency = latency;
        self.shared.latency.store(latency, Ordering::Relaxed);
        context.set_latency_samples(latency);
        true
    }

    fn reset(&mut self) {
        if let Some(chain) = self.chain.as_mut() {
            chain.reset();
        }
        self.midi = MidiState::default();
    }

    fn process(&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>) -> ProcessStatus {
        if self.chain.is_none() {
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

        if let Some(test) = self.test.as_mut() {
            self.midi.held = test.notes;
            let sr = self.chain.as_ref().unwrap().sample_rate();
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

            let settings = self.params.settings(&self.midi);
            let chain = self.chain.as_mut().unwrap();
            let latency = chain.latency(&settings);
            if latency != self.latency {
                self.latency = latency;
                self.shared.latency.store(latency, Ordering::Relaxed);
                context.set_latency_samples(latency);
            }
            let shared = &self.shared;
            let tap = |dry: &[f32], wet: &[f32]| {
                if watching {
                    shared.push(dry, wet);
                }
            };
            if mono {
                let right = &mut self.spare[pos..end];
                right.copy_from_slice(&left[pos..end]);
                chain.process(&mut left[pos..end], right, &settings, tap);
            } else {
                chain.process(&mut left[pos..end], &mut rest[0][pos..end], &settings, tap);
            }
            if watching {
                shared.allowed.store(settings.map.allowed as u32, Ordering::Relaxed);
                shared.set_notes(self.midi.held, settings.map.exact);
            }
            pos = end;
        }
        while let Some(event) = next {
            self.handle(event);
            next = context.next_event();
        }
        // Resonators and long frames ring on after the input stops.
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Isonoe {
    const CLAP_ID: &'static str = "org.isonoe.isonoe";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Pulls any sound, pitched or not, onto the notes you choose");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::PitchCorrection, ClapFeature::PitchShifter, ClapFeature::Filter, ClapFeature::Stereo, ClapFeature::Mono];
}

#[cfg(feature = "vst3")]
impl Vst3Plugin for Isonoe {
    const VST3_CLASS_ID: [u8; 16] = *b"IsonoePitchRemap";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::PitchShift, Vst3SubCategory::Filter];
}

nih_export_clap!(Isonoe);
#[cfg(feature = "vst3")]
nih_export_vst3!(Isonoe);
