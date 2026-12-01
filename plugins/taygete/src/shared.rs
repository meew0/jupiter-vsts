//! State shared between the plugin shell, the audio engine and the editor.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crossbeam_channel::{unbounded, Sender};
use parking_lot::RwLock;

use crate::engine::{Command, EngineShared, Snapshot};
use crate::library;
use crate::model::{Project, NUM_SLOTS};

pub struct Shared {
    pub engine: Arc<EngineShared>,
    /// The authoritative project. Only non-realtime threads touch this.
    pub project: Arc<RwLock<Project>>,
    /// Bumped whenever the project is replaced from outside the editor (host state restore).
    pub state_rev: AtomicU64,
    preview_tx: Sender<String>,
}

impl Shared {
    pub fn new(project: Arc<RwLock<Project>>) -> Arc<Self> {
        let engine = EngineShared::new();
        let (preview_tx, preview_rx) = unbounded::<String>();
        let eng = engine.clone();
        // Decoding happens off the GUI thread so sweeping through the map stays fluid.
        let _ = std::thread::Builder::new().name("taygete-preview".into()).spawn(move || {
            while let Ok(mut path) = preview_rx.recv() {
                // Only the most recent request matters.
                while let Ok(newer) = preview_rx.try_recv() {
                    path = newer;
                }
                if let Some(data) = library::global().store.get(&path) {
                    let peak = data.l.iter().chain(data.r.iter()).fold(0f32, |m, v| m.max(v.abs()));
                    let gain = (0.7 / peak.max(1e-4)).min(4.0);
                    eng.send(Command::Preview(data, gain));
                }
            }
        });
        Arc::new(Self { engine, project, state_rev: AtomicU64::new(1), preview_tx })
    }

    /// Auditions a file without loading it into a slot.
    pub fn preview(&self, path: &str) {
        let _ = self.preview_tx.send(path.to_string());
    }

    /// Builds an engine snapshot from a project, loading any samples that are needed.
    pub fn snapshot(project: &Project) -> Snapshot {
        let store = &library::global().store;
        let mut snap = Snapshot { project: project.clone(), ..Default::default() };
        snap.project.sanitize();
        for i in 0..NUM_SLOTS {
            let slot = &project.slots[i];
            if let Some(s) = &slot.sample {
                snap.samples[i] = store.get(&s.path);
            }
            if slot.wander > 0.0 {
                snap.wander[i] = slot.wander_pool.iter().filter_map(|p| store.get(p)).collect();
            }
        }
        snap
    }

    pub fn publish(&self, project: &Project) {
        self.engine.publish(Self::snapshot(project));
    }

    pub fn publish_current(&self) {
        let p = self.project.read().clone();
        self.publish(&p);
    }

    pub fn bump_state(&self) {
        self.state_rev.fetch_add(1, Ordering::AcqRel);
    }
}
