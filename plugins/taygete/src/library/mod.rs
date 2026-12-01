//! The sample library: scanning, analysis cache, similarity queries and the decoded-audio store.
//!
//! One library is shared by every plugin instance in the process and cached on disk, so a
//! large collection only has to be analysed once.

pub mod classify;
pub mod decode;
pub mod embed;
pub mod features;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::UNIX_EPOCH;

use parking_lot::{Mutex, RwLock};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::model::Category;
pub use decode::SampleData;
use embed::SIM_DIM;

const LIBRARY_VERSION: u32 = 3;
/// Files longer than this are treated as loops/songs and left out of the map.
pub const MAX_ONESHOT_SECONDS: f32 = 12.0;
/// Hard limit for anything loaded for playback.
pub const MAX_PLAY_SECONDS: f32 = 30.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SampleMeta {
    pub path: String,
    pub name: String,
    pub root: u16,
    pub category: Category,
    /// True if the category came from the file/folder name rather than from the sound.
    pub named: bool,
    pub length: f32,
    pub main_freq: f32,
    pub brightness: f32,
    pub noisiness: f32,
    pub drumminess: f32,
    pub attack: f32,
    pub peak_db: f32,
    pub pos: [f32; 2],
    pub mtime: u64,
    pub size: u64,
    pub feat: Vec<f32>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Library {
    pub version: u32,
    pub roots: Vec<String>,
    pub samples: Vec<SampleMeta>,
    /// Flat `samples.len() * SIM_DIM` similarity vectors.
    pub sim: Vec<f32>,
    /// Files that were looked at and rejected (too long, silent, unreadable): (path, mtime, size).
    pub skipped: Vec<(String, u64, u64)>,
    #[serde(skip)]
    pub by_path: HashMap<String, u32>,
}

impl Library {
    fn index(&mut self) {
        self.by_path = self.samples.iter().enumerate().map(|(i, s)| (s.path.clone(), i as u32)).collect();
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn index_of(&self, path: &str) -> Option<usize> {
        self.by_path.get(path).map(|&i| i as usize)
    }

    pub fn sim_vec(&self, i: usize) -> &[f32] {
        &self.sim[i * SIM_DIM..(i + 1) * SIM_DIM]
    }

    /// Acoustic distance between two samples, with a mild penalty for differing categories.
    pub fn distance(&self, a: usize, b: usize) -> f32 {
        let (va, vb) = (self.sim_vec(a), self.sim_vec(b));
        let mut d = 0f32;
        for i in 0..SIM_DIM {
            let x = va[i] - vb[i];
            d += x * x;
        }
        if self.samples[a].category != self.samples[b].category {
            d += 0.12;
        }
        d
    }

    /// The `count` samples most similar to `anchor` among `candidates`, nearest first.
    /// The anchor itself is never included.
    pub fn nearest(&self, anchor: usize, candidates: &[u32], count: usize) -> Vec<u32> {
        if anchor >= self.len() || self.sim.len() < self.len() * SIM_DIM {
            return Vec::new();
        }
        let mut d: Vec<(f32, u32)> = candidates
            .par_iter()
            .filter(|&&c| c as usize != anchor)
            .map(|&c| (self.distance(anchor, c as usize), c))
            .collect();
        let count = count.min(d.len());
        if count == 0 {
            return Vec::new();
        }
        if count < d.len() {
            d.select_nth_unstable_by(count - 1, |a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            d.truncate(count);
        }
        d.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        d.into_iter().map(|x| x.1).collect()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub roots: Vec<String>,
    pub favorites: HashSet<String>,
    pub ui_scale: f32,
}

#[derive(Clone, Debug, Default)]
pub struct ScanStatus {
    pub running: bool,
    pub phase: String,
    pub done: usize,
    pub total: usize,
    pub message: String,
}

pub struct LibraryHandle {
    lib: RwLock<Arc<Library>>,
    pub revision: AtomicU64,
    pub config: Mutex<Config>,
    pub scan: Mutex<ScanStatus>,
    scan_done: AtomicUsize,
    scanning: AtomicBool,
    rescan: AtomicBool,
    pub store: SampleStore,
}

pub fn data_dir() -> PathBuf {
    let d = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("taygete");
    let _ = std::fs::create_dir_all(&d);
    d
}

static GLOBAL: OnceLock<Arc<LibraryHandle>> = OnceLock::new();

/// The process-wide library, loaded from disk on first use.
pub fn global() -> &'static Arc<LibraryHandle> {
    GLOBAL.get_or_init(|| {
        let h = Arc::new(LibraryHandle::new());
        h.load();
        h
    })
}

impl LibraryHandle {
    pub fn new() -> Self {
        Self {
            lib: RwLock::new(Arc::new(Library::default())),
            revision: AtomicU64::new(1),
            config: Mutex::new(Config::default()),
            scan: Mutex::new(ScanStatus::default()),
            scan_done: AtomicUsize::new(0),
            scanning: AtomicBool::new(false),
            rescan: AtomicBool::new(false),
            store: SampleStore::default(),
        }
    }

    pub fn get(&self) -> Arc<Library> {
        self.lib.read().clone()
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn load(&self) {
        let dir = data_dir();
        if let Ok(s) = std::fs::read_to_string(dir.join("config.json")) {
            if let Ok(c) = serde_json::from_str::<Config>(&s) {
                *self.config.lock() = c;
            }
        }
        if let Ok(bytes) = std::fs::read(dir.join("library.bin")) {
            if let Ok(mut lib) = bincode::deserialize::<Library>(&bytes) {
                if lib.version == LIBRARY_VERSION && lib.sim.len() == lib.samples.len() * SIM_DIM {
                    lib.index();
                    *self.lib.write() = Arc::new(lib);
                    self.revision.fetch_add(1, Ordering::AcqRel);
                }
            }
        }
    }

    pub fn save_config(&self) {
        let c = self.config.lock().clone();
        if let Ok(s) = serde_json::to_string_pretty(&c) {
            let _ = std::fs::write(data_dir().join("config.json"), s);
        }
    }

    pub fn is_favorite(&self, path: &str) -> bool {
        self.config.lock().favorites.contains(path)
    }

    pub fn toggle_favorite(&self, path: &str) -> bool {
        let now = {
            let mut c = self.config.lock();
            if c.favorites.remove(path) {
                false
            } else {
                c.favorites.insert(path.to_string());
                true
            }
        };
        self.save_config();
        now
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::Acquire)
    }

    pub fn scan_status(&self) -> ScanStatus {
        let mut s = self.scan.lock().clone();
        if s.running && s.phase == "Analysing samples" {
            s.done = self.scan_done.load(Ordering::Relaxed);
        }
        s
    }

    fn set_phase(&self, phase: &str, done: usize, total: usize) {
        let mut s = self.scan.lock();
        s.running = true;
        s.phase = phase.to_string();
        s.done = done;
        s.total = total;
    }

    fn save_library(lib: &Library) {
        if let Ok(bytes) = bincode::serialize(lib) {
            let path = data_dir().join("library.bin");
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    /// Looks for new, changed and removed files once per process, in the background.
    pub fn auto_scan_once(self: &Arc<Self>) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            if !self.config.lock().roots.is_empty() {
                self.start_scan(false);
            }
        });
    }

    /// Starts a background scan of all configured folders. `force` re-analyses every file.
    pub fn start_scan(self: &Arc<Self>, force: bool) {
        if self.scanning.swap(true, Ordering::AcqRel) {
            // A scan is running; make it go round once more so this request is not lost.
            self.rescan.store(true, Ordering::Release);
            return;
        }
        let this = self.clone();
        let _ = std::thread::Builder::new().name("taygete-scan".into()).spawn(move || {
            let mut force = force;
            loop {
                // A panic in here must not leave the library stuck in "scanning" for good.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| this.scan_blocking(force)));
                let msg = result.unwrap_or_else(|_| "The scan stopped unexpectedly; the library was left as it was.".into());
                if this.rescan.swap(false, Ordering::AcqRel) {
                    force = false;
                    continue;
                }
                let mut s = this.scan.lock();
                s.running = false;
                s.message = msg;
                this.scanning.store(false, Ordering::Release);
                break;
            }
        });
    }

    /// Runs a scan on the calling thread. Returns a human readable summary.
    pub fn scan_blocking(&self, force: bool) -> String {
        self.scan_with(force, false)
    }

    /// Like `scan_blocking`, optionally redrawing the map even when no files changed.
    pub fn scan_with(&self, force: bool, relayout: bool) -> String {
        let roots = self.config.lock().roots.clone();
        let old = self.get();
        self.set_phase("Looking for files", 0, 0);

        // 1. Find audio files.
        let mut files: Vec<(String, u16, u64, u64)> = Vec::new();
        let mut seen = HashSet::new();
        let mut unavailable: Vec<usize> = Vec::new();
        for (ri, root) in roots.iter().enumerate() {
            let mut walked = 0usize;
            for entry in walkdir::WalkDir::new(root).follow_links(true).into_iter().filter_map(|e| e.ok()) {
                if !entry.file_type().is_file() || !decode::is_audio_file(entry.path()) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy();
                if name.starts_with("._") {
                    continue;
                }
                walked += 1;
                let Some(path) = entry.path().to_str().map(|s| s.to_string()) else { continue };
                if !seen.insert(path.clone()) {
                    continue;
                }
                let (mtime, size) = entry
                    .metadata()
                    .ok()
                    .map(|m| {
                        let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs());
                        (t.unwrap_or(0), m.len())
                    })
                    .unwrap_or((0, 0));
                files.push((path, ri as u16, mtime, size));
                if files.len() % 500 == 0 {
                    self.set_phase("Looking for files", files.len(), 0);
                }
            }
            // A folder that has vanished, or that suddenly holds nothing although it had samples
            // before, is most likely an unmounted drive. Never throw analysis away for that.
            let had_samples = old.samples.iter().any(|m| Path::new(&m.path).starts_with(root));
            if !Path::new(root).is_dir() || (walked == 0 && had_samples) {
                unavailable.push(ri);
            }
        }
        files.sort();

        // 2. Reuse what we already know.
        let old_skipped: HashSet<(&str, u64, u64)> =
            if force { HashSet::new() } else { old.skipped.iter().map(|s| (s.0.as_str(), s.1, s.2)).collect() };
        let mut kept: Vec<SampleMeta> = Vec::new();
        let mut skipped: Vec<(String, u64, u64)> = Vec::new();
        let mut todo: Vec<(String, u16, u64, u64)> = Vec::new();
        for f in files {
            if !force {
                if let Some(i) = old.index_of(&f.0) {
                    let m = &old.samples[i];
                    if m.mtime == f.2 && m.size == f.3 && m.feat.len() == features::FEAT_DIM {
                        let mut m = m.clone();
                        m.root = f.1;
                        kept.push(m);
                        continue;
                    }
                }
                if old_skipped.contains(&(f.0.as_str(), f.2, f.3)) {
                    skipped.push((f.0, f.2, f.3));
                    continue;
                }
            }
            todo.push(f);
        }
        if !unavailable.is_empty() {
            let mut have: HashSet<String> = kept.iter().map(|m| m.path.clone()).collect();
            for &ri in &unavailable {
                let root = &roots[ri];
                for m in old.samples.iter().filter(|m| Path::new(&m.path).starts_with(root)) {
                    if m.feat.len() == features::FEAT_DIM && have.insert(m.path.clone()) {
                        let mut m = m.clone();
                        m.root = ri as u16;
                        kept.push(m);
                    }
                }
                skipped.extend(old.skipped.iter().filter(|s| Path::new(&s.0).starts_with(root)).cloned());
            }
        }
        let removed = old.len().saturating_sub(kept.len());
        let n_new = todo.len();

        // 3. Analyse new files in parallel.
        self.scan_done.store(0, Ordering::Relaxed);
        self.set_phase("Analysing samples", 0, n_new);
        let results: Vec<Result<SampleMeta, (String, u64, u64)>> = todo
            .into_par_iter()
            .map(|(path, root, mtime, size)| {
                let r = decode::decode_file(Path::new(&path), MAX_ONESHOT_SECONDS)
                    .ok()
                    .and_then(|d| features::analyze(&d));
                self.scan_done.fetch_add(1, Ordering::Relaxed);
                match r {
                    Some(a) => {
                        let name = Path::new(&path)
                            .file_stem()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default();
                        Ok(SampleMeta {
                            path,
                            name,
                            root,
                            category: Category::Perc,
                            named: false,
                            length: a.length,
                            main_freq: a.main_freq,
                            brightness: a.brightness,
                            noisiness: a.noisiness,
                            drumminess: a.drumminess,
                            attack: a.attack,
                            peak_db: a.peak_db,
                            pos: [0.5, 0.5],
                            mtime,
                            size,
                            feat: a.feat,
                        })
                    }
                    None => Err((path, mtime, size)),
                }
            })
            .collect();
        let mut n_rejected = 0;
        for r in results {
            match r {
                Ok(m) => kept.push(m),
                Err(s) => {
                    n_rejected += 1;
                    skipped.push(s)
                }
            }
        }
        let changed = force || relayout || n_new > n_rejected || removed > 0 || old.roots != roots;
        let offline_note = if unavailable.is_empty() {
            String::new()
        } else {
            format!(" {} folder(s) could not be reached; their samples were kept as they were.", unavailable.len())
        };
        if !changed && !old.is_empty() {
            if n_rejected > 0 {
                // Remember the rejects so they are not decoded again on every scan.
                let mut lib = Library {
                    version: LIBRARY_VERSION,
                    roots: old.roots.clone(),
                    samples: old.samples.clone(),
                    sim: old.sim.clone(),
                    skipped,
                    by_path: HashMap::new(),
                };
                lib.index();
                Self::save_library(&lib);
                *self.lib.write() = Arc::new(lib);
            }
            return format!("Library is up to date ({} samples).{offline_note}", old.len());
        }
        kept.sort_by(|a, b| a.path.cmp(&b.path));

        // 4. Similarity space and categories.
        self.set_phase("Organising by sound", 0, 0);
        let sim = {
            let feats: Vec<&[f32]> = kept.iter().map(|m| m.feat.as_slice()).collect();
            embed::similarity_space(&feats)
        };
        let labels: Vec<Option<Category>> = kept
            .iter()
            .map(|m| {
                let root = roots.get(m.root as usize).map(|s| s.as_str()).unwrap_or("");
                let root_name = Path::new(root).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let rel = m.path.strip_prefix(root).unwrap_or(&m.path);
                classify::classify_by_name(&format!("{}/{}", root_name, rel.trim_start_matches('/')))
            })
            .collect();
        let voted = embed::propagate_labels(&sim, &labels);
        for (i, m) in kept.iter_mut().enumerate() {
            match (labels[i], voted[i]) {
                (Some(c), _) => {
                    m.category = c;
                    m.named = true;
                }
                (None, Some(c)) => {
                    m.category = c;
                    m.named = false;
                }
                (None, None) => {
                    m.category =
                        classify::classify_by_sound(m.length, m.main_freq, m.brightness, m.noisiness, m.drumminess);
                    m.named = false;
                }
            }
        }

        // 5. 2D layout.
        self.set_phase("Drawing the map", 0, 100);
        let cats: Vec<Category> = kept.iter().map(|m| m.category).collect();
        let scan = &self.scan;
        let pos = embed::layout(&sim, &cats, &|p| {
            scan.lock().done = (p * 100.0) as usize;
        });
        for (m, p) in kept.iter_mut().zip(pos) {
            m.pos = p;
        }

        let mut lib = Library { version: LIBRARY_VERSION, roots, samples: kept, sim, skipped, by_path: HashMap::new() };
        lib.index();
        self.set_phase("Saving", 0, 0);
        Self::save_library(&lib);
        let n = lib.len();
        self.store.retry_failed();
        *self.lib.write() = Arc::new(lib);
        self.revision.fetch_add(1, Ordering::AcqRel);
        format!("{n} samples in the library ({n_new} analysed, {n_rejected} skipped, {removed} removed).{offline_note}")
    }
}

/// A small cache of decoded samples for playback.
#[derive(Default)]
pub struct SampleStore {
    cache: Mutex<StoreInner>,
}

#[derive(Default)]
struct StoreInner {
    map: HashMap<String, (Arc<SampleData>, u64)>,
    tick: u64,
    bytes: usize,
    /// Files that could not be decoded, so they are not retried on every frame.
    failed: HashSet<String>,
}

const STORE_CAPACITY: usize = 512;
/// Decoded audio kept around for quick re-auditioning, in bytes.
const STORE_BUDGET: usize = 384 << 20;

fn sample_bytes(d: &SampleData) -> usize {
    d.frames() * 2 * std::mem::size_of::<f32>()
}

impl SampleStore {
    /// Forget which files failed to load (after a rescan they may be back).
    pub fn retry_failed(&self) {
        self.cache.lock().failed.clear();
    }

    pub fn get(&self, path: &str) -> Option<Arc<SampleData>> {
        {
            let mut c = self.cache.lock();
            c.tick += 1;
            let tick = c.tick;
            if let Some(e) = c.map.get_mut(path) {
                e.1 = tick;
                return Some(e.0.clone());
            }
            if c.failed.contains(path) {
                return None;
            }
        }
        // Decode without holding the lock; another thread may be doing the same file, which
        // only costs a little duplicated work.
        let Ok(data) = decode::decode_file(Path::new(path), MAX_PLAY_SECONDS) else {
            let mut c = self.cache.lock();
            if c.failed.len() > 4096 {
                c.failed.clear();
            }
            c.failed.insert(path.to_string());
            return None;
        };
        let data = Arc::new(data);
        let mut c = self.cache.lock();
        if let Some(e) = c.map.get(path) {
            return Some(e.0.clone());
        }
        c.bytes += sample_bytes(&data);
        if c.map.len() >= STORE_CAPACITY || c.bytes > STORE_BUDGET {
            // Evict least recently used samples that nobody else is holding, down to 3/4.
            let mut ages: Vec<(u64, String)> = c
                .map
                .iter()
                .filter(|(_, v)| Arc::strong_count(&v.0) == 1)
                .map(|(k, v)| (v.1, k.clone()))
                .collect();
            ages.sort();
            for (_, k) in ages {
                if c.map.len() < STORE_CAPACITY * 3 / 4 && c.bytes <= STORE_BUDGET * 3 / 4 {
                    break;
                }
                if let Some(e) = c.map.remove(&k) {
                    c.bytes = c.bytes.saturating_sub(sample_bytes(&e.0));
                }
            }
        }
        let tick = c.tick;
        c.map.insert(path.to_string(), (data.clone(), tick));
        Some(data)
    }
}
