//! K-SPACE: an MRI scanner as an instrument.

pub mod engine;

#[cfg(feature = "plugin")]
mod editor;
#[cfg(feature = "plugin")]
mod params;
#[cfg(feature = "plugin")]
pub use plugin::KSpace;

/// How many frames the editor has drawn, over all its windows.
#[cfg(feature = "plugin")]
#[doc(hidden)]
pub fn editor_frames() -> u64 {
    editor::FRAMES.load(std::sync::atomic::Ordering::Relaxed)
}

/// The editor on its own, for `examples/reopen.rs`, which plays the host for it.
#[cfg(feature = "plugin")]
#[doc(hidden)]
pub fn standalone_editor() -> Option<Box<dyn nih_plug::prelude::Editor>> {
    editor::create(std::sync::Arc::new(params::KSpaceParams::default()), engine::Engine::new(48000.0).shared.clone())
}

#[cfg(feature = "plugin")]
#[allow(semicolon_in_expressions_from_non_local_macros)]
mod plugin {
    use crate::engine::Engine;
    use crate::params::KSpaceParams;
    use nih_plug::prelude::*;
    use std::num::NonZeroU32;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    /// Parameters are picked up at least this often, in samples.
    const MAX_BLOCK: usize = 64;

    pub struct KSpace {
        params: Arc<KSpaceParams>,
        engine: Engine,
        gui_gate: bool,
    }

    impl Default for KSpace {
        fn default() -> Self {
            Self { params: Arc::new(KSpaceParams::default()), engine: Engine::new(48000.0), gui_gate: false }
        }
    }

    impl Plugin for KSpace {
        const NAME: &'static str = "K-SPACE";
        const VENDOR: &'static str = "K-SPACE";
        const URL: &'static str = "";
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
            crate::editor::create(self.params.clone(), self.engine.shared.clone())
        }

        fn initialize(
            &mut self,
            _layout: &AudioIOLayout,
            config: &BufferConfig,
            _context: &mut impl InitContext<Self>,
        ) -> bool {
            self.engine.set_sample_rate(config.sample_rate);
            true
        }

        fn reset(&mut self) {
            self.engine.reset();
        }

        fn process(
            &mut self,
            buffer: &mut Buffer,
            _aux: &mut AuxiliaryBuffers,
            context: &mut impl ProcessContext<Self>,
        ) -> ProcessStatus {
            let transport = context.transport();
            let tempo = transport.tempo.unwrap_or(120.0);
            self.engine.set_transport(transport.playing, transport.pos_seconds().unwrap_or(0.0));
            let n = buffer.samples();
            let channels = buffer.as_slice();
            let (left, right) = channels.split_at_mut(1);
            let (left, right) = (&mut *left[0], &mut *right[0]);

            // The scan button in the GUI holds a note of its own.
            const GUI_NOTE: u8 = 45;
            let gate = self.engine.shared.gui_gate.load(Ordering::Relaxed);
            if gate != self.gui_gate {
                self.gui_gate = gate;
                if gate {
                    self.engine.note_on(GUI_NOTE, 0.8);
                } else {
                    self.engine.note_off(GUI_NOTE);
                }
            }
            // A one-shot ends by itself: the button is a trigger then.
            if self.gui_gate && self.params.one_shot.value() {
                self.gui_gate = false;
                self.engine.shared.gui_gate.store(false, Ordering::Relaxed);
            }

            let mut next_event = context.next_event();
            let mut start = 0;
            while start < n {
                let mut end = (start + MAX_BLOCK).min(n);
                // Notes are sample accurate: the block is split at every event.
                loop {
                    match next_event {
                        Some(event) if event.timing() as usize <= start => {
                            match event {
                                NoteEvent::NoteOn { note, velocity, .. } => self.engine.note_on(note, velocity),
                                NoteEvent::NoteOff { note, .. } => self.engine.note_off(note),
                                NoteEvent::Choke { note, .. } => self.engine.note_off(note),
                                NoteEvent::MidiPitchBend { value, .. } => {
                                    self.engine.set_pitch_bend((value - 0.5) * 4.0)
                                }
                                // All sound off, all notes off.
                                NoteEvent::MidiCC { cc: 120 | 123, .. } => self.engine.all_notes_off(),
                                _ => (),
                            }
                            next_event = context.next_event();
                        }
                        Some(event) if (event.timing() as usize) < end => {
                            end = event.timing() as usize;
                            break;
                        }
                        _ => break,
                    }
                }
                let p = self.params.snapshot();
                self.engine.process(&p, tempo, &mut left[start..end], &mut right[start..end]);
                start = end;
            }
            ProcessStatus::KeepAlive
        }
    }

    impl ClapPlugin for KSpace {
        const CLAP_ID: &'static str = "audio.k-space.mri-synth";
        const CLAP_DESCRIPTION: Option<&'static str> =
            Some("A virtual instrument emulating the sounds of an MRI scanner");
        const CLAP_MANUAL_URL: Option<&'static str> = None;
        const CLAP_SUPPORT_URL: Option<&'static str> = None;
        const CLAP_FEATURES: &'static [ClapFeature] =
            &[ClapFeature::Instrument, ClapFeature::Synthesizer, ClapFeature::Stereo];
    }

    impl Vst3Plugin for KSpace {
        const VST3_CLASS_ID: [u8; 16] = *b"KSpaceMRISynth01";
        const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
            &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth, Vst3SubCategory::Stereo];
    }

    nih_export_clap!(KSpace);
    nih_export_vst3!(KSpace);
}
