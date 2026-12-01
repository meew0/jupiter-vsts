//! Chaldene: a spectral synthesiser that charts samples as a playable map of timbres.

pub mod analysis;
pub mod engine;
pub mod gui;
pub mod params;
pub mod shared;

use std::num::NonZeroU32;
use std::sync::Arc;

use nih_plug::prelude::*;

use engine::fx::Fx;
use engine::Engine;
use params::{BlockParams, ChaldeneParams};
use shared::Shared;

pub struct Chaldene {
    params: Arc<ChaldeneParams>,
    shared: Arc<Shared>,
    engine: Option<Engine>,
}

impl Default for Chaldene {
    fn default() -> Self {
        let params = Arc::new(ChaldeneParams::default());
        // Handy for the standalone build: CHALDENE_SAMPLES=a.wav:b.flac starts with those loaded.
        if let Some(list) = std::env::var_os("CHALDENE_SAMPLES") {
            let mut patch = params.patch.write();
            for (i, path) in std::env::split_paths(&list).take(analysis::embed::NUM_LAYERS).enumerate() {
                // An empty entry leaves that slot as it is (":b.wav" loads only the second).
                if path.as_os_str().is_empty() {
                    continue;
                }
                patch.layers[i].path = path.to_string_lossy().to_string();
                if i == 0 {
                    patch.first_light = false;
                }
            }
        }
        Self { shared: Shared::new(params.clone()), params, engine: None }
    }
}

impl Chaldene {
    fn handle(engine: &mut Engine, event: NoteEvent<()>, p: &BlockParams) {
        match event {
            NoteEvent::NoteOn { note, channel, voice_id, velocity, .. } => engine.note_on(note, channel, voice_id, velocity, p, None),
            NoteEvent::NoteOff { note, channel, voice_id, .. } => engine.note_off(note, channel, voice_id),
            NoteEvent::Choke { note, channel, voice_id, .. } => engine.choke(note, channel, voice_id),
            NoteEvent::PolyTuning { note, channel, voice_id, tuning, .. } => engine.poly_tuning(note, channel, voice_id, tuning),
            NoteEvent::PolyPressure { note, channel, voice_id, pressure, .. } => engine.poly_pressure(note, channel, voice_id, pressure),
            NoteEvent::PolyBrightness { note, channel, voice_id, brightness, .. } => engine.poly_slide(note, channel, voice_id, brightness),
            NoteEvent::MidiPitchBend { value, .. } => engine.set_bend((value - 0.5) * 2.0),
            NoteEvent::MidiCC { cc: 64, value, .. } => engine.set_sustain(value >= 0.5),
            _ => {}
        }
    }
}

impl Plugin for Chaldene {
    const NAME: &'static str = "Chaldene";
    const VENDOR: &'static str = "Chaldene";
    const URL: &'static str = "https://example.com/chaldene";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        gui::create(self.params.editor_state.clone(), self.shared.clone())
    }

    fn initialize(&mut self, _layout: &AudioIOLayout, buffer_config: &BufferConfig, _context: &mut impl InitContext<Self>) -> bool {
        // This also runs after the host restores state, so the samples are (re)loaded from here.
        self.shared.wake();
        self.shared.push_cfg();
        // A state restore lands here too, possibly while audio runs: keep the engine if it fits.
        if self.engine.as_ref().map(|e| e.sample_rate() != buffer_config.sample_rate).unwrap_or(true) {
            self.engine = Some(Engine::new(self.shared.engine.clone(), buffer_config.sample_rate, &self.params.snapshot(120.0)));
        }
        true
    }

    fn reset(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            e.panic();
        }
    }

    fn process(&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>) -> ProcessStatus {
        let Some(engine) = self.engine.as_mut() else { return ProcessStatus::KeepAlive };
        let tempo = context.transport().tempo.unwrap_or(120.0) as f32;
        let p = self.params.snapshot(tempo);
        let n = buffer.samples();
        let out = buffer.as_slice();
        if out.len() < 2 {
            return ProcessStatus::KeepAlive;
        }
        let (l, r) = out.split_at_mut(1);
        let (l, r) = (&mut l[0][..n], &mut r[0][..n]);

        let mut pos = 0;
        let mut next = context.next_event();
        while pos < n {
            while let Some(event) = next {
                if event.timing() as usize > pos {
                    break;
                }
                Self::handle(engine, event, &p);
                next = context.next_event();
            }
            let end = next.map(|e| (e.timing() as usize).min(n)).unwrap_or(n).max(pos + 1);
            engine.process(&mut l[pos..end], &mut r[pos..end], &p);
            pos = end;
        }
        while let Some(event) = next {
            Self::handle(engine, event, &p);
            next = context.next_event();
        }

        for i in 0..n {
            let g = self.params.gain.smoothed.next();
            l[i] *= g;
            r[i] *= g;
        }
        Fx::limit(l, r);
        engine.meter(l, r);
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Chaldene {
    const CLAP_ID: &'static str = "org.chaldene.chaldene";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Spectral synthesiser that charts samples as a playable map of timbres");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Synthesizer, ClapFeature::Sampler, ClapFeature::Stereo];
}

#[cfg(feature = "vst3")]
impl Vst3Plugin for Chaldene {
    const VST3_CLASS_ID: [u8; 16] = *b"ChaldeneSpecSyn1";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth, Vst3SubCategory::Sampler, Vst3SubCategory::Stereo];
}

nih_export_clap!(Chaldene);
#[cfg(feature = "vst3")]
nih_export_vst3!(Chaldene);
