//! State shared between the plugin shell, the audio engine and the editor, and the background
//! worker that analyses samples and lays out the map.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use parking_lot::Mutex;

use crate::analysis::embed::{self, Atlas, Base, NUM_LAYERS};
use crate::analysis::{self, Layer, DEFAULT_ROOT};
use crate::engine::EngineShared;
use crate::params::{ChaldeneParams, EngineCfg, Patch, MAX_NODES};

#[derive(Clone, Default)]
pub struct Status {
    pub busy: bool,
    pub progress: f32,
    pub message: String,
    pub errors: [Option<String>; NUM_LAYERS],
}

/// What an atlas is built from.
#[derive(Clone, PartialEq, Default)]
struct Source {
    paths: [String; NUM_LAYERS],
    first_light: bool,
}

impl Source {
    fn of(patch: &Patch) -> Self {
        let paths: [String; NUM_LAYERS] = std::array::from_fn(|i| patch.layers[i].path.clone());
        // The built-in sound sits in the first slot until that slot is given something else.
        let first_light = patch.first_light && paths[0].is_empty();
        Self { paths, first_light }
    }
}

/// The layout controls, in steps small enough to look continuous.
fn layout_of(params: &ChaldeneParams) -> (i32, i32) {
    ((params.scatter.value() * 250.0).round() as i32, (params.mingle.value() * 250.0).round() as i32)
}

pub struct Shared {
    pub engine: Arc<EngineShared>,
    pub params: Arc<ChaldeneParams>,
    pub status: Mutex<Status>,
    /// What the atlas the engine has now was made from.
    built: Mutex<Option<(Source, (i32, i32))>>,
    /// Set once something actually needs an atlas, so that a host merely scanning the plugin
    /// does not set off an analysis.
    awake: AtomicBool,
    next_id: AtomicU64,
    cache: Mutex<HashMap<String, Arc<Layer>>>,
}

impl Shared {
    pub fn new(params: Arc<ChaldeneParams>) -> Arc<Self> {
        let shared = Arc::new(Self {
            engine: EngineShared::new(),
            params,
            status: Mutex::new(Status::default()),
            built: Mutex::new(None),
            awake: AtomicBool::new(false),
            next_id: AtomicU64::new(1),
            cache: Mutex::new(HashMap::new()),
        });
        // One worker per instance keeps the atlas in step with the patch and the layout
        // controls, whoever changes them: the editor, the host restoring a state, automation.
        // It holds no reference between rounds and ends when the instance is gone.
        let weak: Weak<Shared> = Arc::downgrade(&shared);
        let _ = std::thread::Builder::new().name("chaldene-atlas".into()).spawn(move || {
            let mut base: Option<(Source, Arc<Base>)> = None;
            loop {
                let Some(this) = weak.upgrade() else { break };
                if this.awake.load(Ordering::Acquire) {
                    this.round(&mut base);
                }
                drop(this);
                std::thread::sleep(Duration::from_millis(25));
            }
        });
        shared
    }

    /// Asks for the atlas to be kept up to date from now on. Cheap; call it whenever.
    pub fn wake(&self) {
        self.awake.store(true, Ordering::Release);
    }

    /// Returns once the atlas matches the patch and the layout controls.
    pub fn wait_until_ready(&self) {
        self.wake();
        loop {
            let want = (Source::of(&self.params.patch.read()), layout_of(&self.params));
            if self.built.lock().as_ref() == Some(&want) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn round(&self, base: &mut Option<(Source, Arc<Base>)>) {
        let want = Source::of(&self.params.patch.read());
        let layout = layout_of(&self.params);
        let stale = base.as_ref().map(|b| b.0 != want).unwrap_or(true);
        if stale {
            *base = Some((want.clone(), Arc::new(self.prepare(&want))));
        } else if self.built.lock().as_ref().map(|b| b.1 == layout).unwrap_or(false) {
            return;
        }
        let Some((_, b)) = base.as_ref() else { return };
        let id = self.next_id.fetch_add(1, Ordering::AcqRel);
        let atlas = embed::arrange(b, layout.0 as f32 / 250.0, layout.1 as f32 / 250.0, id);
        self.engine.set_atlas(Arc::new(atlas));
        *self.built.lock() = Some((want, layout));
        if stale {
            let mut st = self.status.lock();
            st.busy = false;
            st.progress = 1.0;
        }
        self.push_cfg();
    }

    fn prepare(&self, want: &Source) -> Base {
        {
            let mut st = self.status.lock();
            st.busy = true;
            st.progress = 0.0;
            st.message = "listening".into();
        }
        let mut layers: [Option<Arc<Layer>>; NUM_LAYERS] = Default::default();
        let mut errors: [Option<String>; NUM_LAYERS] = Default::default();
        if want.first_light {
            let cached = self.cache.lock().get("").cloned();
            let layer = cached.unwrap_or_else(|| Arc::new(analysis::first_light()));
            self.cache.lock().insert(String::new(), layer.clone());
            layers[0] = Some(layer);
        }
        for i in 0..NUM_LAYERS {
            let path = &want.paths[i];
            if path.is_empty() {
                continue;
            }
            let cached = self.cache.lock().get(path).cloned();
            match cached {
                Some(l) => layers[i] = Some(l),
                None => match analysis::load(Path::new(path)) {
                    Ok(l) => {
                        let l = Arc::new(l);
                        self.cache.lock().insert(path.clone(), l.clone());
                        layers[i] = Some(l);
                    }
                    Err(e) => errors[i] = Some(e),
                },
            }
        }
        // Keep only what is in use (plus the built-in sound, which is small).
        self.cache.lock().retain(|k, _| k.is_empty() || want.paths.contains(k));
        {
            let mut st = self.status.lock();
            st.message = "charting".into();
            st.errors = errors;
        }
        let id = self.next_id.fetch_add(1, Ordering::AcqRel);
        embed::prepare(layers, id, &|f| self.status.lock().progress = f)
    }

    /// Sends the non-parameter settings to the engine.
    pub fn push_cfg(&self) {
        let atlas = self.engine.atlas();
        let patch = self.params.patch.read();
        self.engine.set_cfg(engine_cfg(&patch, &atlas));
    }
}

pub fn effective_root(patch: &Patch, atlas: &Atlas, i: usize) -> f32 {
    patch.layers[i].root.unwrap_or_else(|| atlas.layers[i].as_ref().and_then(|l| l.detected_root).unwrap_or(DEFAULT_ROOT))
}

pub fn engine_cfg(patch: &Patch, atlas: &Atlas) -> EngineCfg {
    let mut patch = patch.clone();
    patch.sanitize();
    let patch = &patch;
    let mut cfg = EngineCfg::default();
    for i in 0..NUM_LAYERS {
        cfg.root[i] = effective_root(patch, atlas, i);
        cfg.mute[i] = patch.layers[i].mute;
        cfg.region[i] = patch.layers[i].region;
    }
    cfg.n_nodes = patch.nodes.len().min(MAX_NODES);
    for i in 0..cfg.n_nodes {
        cfg.nodes[i] = patch.nodes[i];
    }
    cfg
}
