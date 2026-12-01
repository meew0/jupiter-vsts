//! Taygete: a 2D drum sample explorer, player and sequencer.

pub mod bitwig;
#[cfg(target_os = "linux")]
pub mod dragout;
pub mod engine;
pub mod gui;
pub mod library;
pub mod model;
pub mod presets;
pub mod shared;

use std::num::NonZeroU32;
use std::sync::Arc;

use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use parking_lot::RwLock;

use engine::{Engine, Transport};
use model::{Project, MIDI_BASE_NOTE, NUM_SLOTS};
use shared::Shared;

pub struct Taygete {
    params: Arc<TaygeteParams>,
    shared: Arc<Shared>,
    engine: Option<Engine>,
}

#[derive(Params)]
pub struct TaygeteParams {
    #[persist = "editor-state"]
    editor_state: Arc<EguiState>,
    #[persist = "project"]
    project: Arc<RwLock<Project>>,
    #[id = "output"]
    pub output: FloatParam,
}

impl Default for Taygete {
    fn default() -> Self {
        let project = Arc::new(RwLock::new(Project::default()));
        let params = Arc::new(TaygeteParams {
            editor_state: EguiState::from_size(gui::WIDTH, gui::HEIGHT),
            project: project.clone(),
            output: FloatParam::new(
                "Output",
                util::db_to_gain(0.0),
                FloatRange::Skewed {
                    min: util::db_to_gain(-48.0),
                    max: util::db_to_gain(6.0),
                    factor: FloatRange::gain_skew_factor(-48.0, 6.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(30.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
        });
        Self { params, shared: Shared::new(project), engine: None }
    }
}

impl Plugin for Taygete {
    const NAME: &'static str = "Taygete";
    const VENDOR: &'static str = "Taygete";
    const URL: &'static str = "https://example.com/taygete";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::Basic;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        gui::create(self.params.editor_state.clone(), self.shared.clone())
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        // This also runs after the host restores state, so (re)load the kit here.
        self.shared.publish_current();
        self.shared.bump_state();
        self.engine = Some(Engine::new(self.shared.engine.clone(), buffer_config.sample_rate));
        true
    }

    fn reset(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            e.stop_all();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let Some(engine) = self.engine.as_mut() else { return ProcessStatus::KeepAlive };
        while let Some(event) = context.next_event() {
            if let NoteEvent::NoteOn { timing, note, velocity, .. } = event {
                self.shared.engine.midi_notes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if note >= MIDI_BASE_NOTE && ((note - MIDI_BASE_NOTE) as usize) < NUM_SLOTS {
                    engine.note_on((note - MIDI_BASE_NOTE) as usize, velocity, timing);
                }
            }
        }
        let t = context.transport();
        let transport = Transport { playing: t.playing, tempo: t.tempo, pos_beats: t.pos_beats() };
        let n = buffer.samples();
        let out = buffer.as_slice();
        if out.len() < 2 {
            return ProcessStatus::KeepAlive;
        }
        let (l, r) = out.split_at_mut(1);
        engine.process(&mut l[0][..n], &mut r[0][..n], transport);
        for i in 0..n {
            let g = self.params.output.smoothed.next();
            l[0][i] *= g;
            r[0][i] *= g;
        }
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Taygete {
    const CLAP_ID: &'static str = "org.taygete.taygete";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("2D drum sample explorer, player and sequencer");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] =
        &[ClapFeature::Instrument, ClapFeature::Sampler, ClapFeature::Drum, ClapFeature::DrumMachine, ClapFeature::Stereo];
}

#[cfg(feature = "vst3")]
impl Vst3Plugin for Taygete {
    const VST3_CLASS_ID: [u8; 16] = *b"TaygeteDrumMap01";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Drum, Vst3SubCategory::Sampler, Vst3SubCategory::Stereo];
}

nih_export_clap!(Taygete);
#[cfg(feature = "vst3")]
nih_export_vst3!(Taygete);
