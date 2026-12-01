//! The editor. All state here is GUI-only; edits to the project are published to the engine at
//! the end of each frame.

mod combine;
mod dialogs;
mod edit;
mod map;
mod slots;
pub mod widgets;

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::{unbounded, Receiver, Sender};
use nih_plug::prelude::Editor;
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, Key, Rect, Sense};
use nih_plug_egui::{create_egui_editor, EguiState};

use crate::engine::Command;
use crate::library::{self, Library};
use crate::model::*;
use crate::presets;
use crate::shared::Shared;
use widgets::*;

pub const WIDTH: u32 = 1556;
pub const HEIGHT: u32 = 940;
/// The header strip: pages, transport, display, what plays the kit, export.
pub(crate) const HEAD_H: f32 = 70.0;
pub(crate) const STATUS_H: f32 = 24.0;
/// The pad deck along the bottom, always in view.
pub(crate) const DECK_H: f32 = 188.0;
pub(crate) const MARGIN: f32 = 12.0;
/// Width of one pad's module; the Sound page's channel strips line up with it.
pub(crate) const STRIP_W: f32 = 170.0;
pub(crate) const SIM_LEN: usize = 24;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Browse,
    Sound,
    Beat,
}

#[derive(Clone, Default)]
pub(crate) struct SimList {
    /// The anchor sample first, then its neighbours from nearest to farthest.
    pub items: Vec<u32>,
    pub pos: usize,
}

pub(crate) struct HotSwap {
    pub slot: usize,
    pub backup: Slot,
}

/// A press-and-drag gesture in the step sequencer.
pub(crate) struct Paint {
    pub lane: usize,
    /// The cell that was pressed.
    pub cell: usize,
    /// Whether the stroke adds (true) or removes.
    pub turn_on: bool,
    /// The pressed cell was already set; it is removed on release unless the pointer moved.
    pub deferred_off: bool,
    pub moved: bool,
    pub travel: f32,
    /// Fractional part of a value drag, so slow drags are not rounded away.
    pub acc: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SeqMode {
    Notes,
    Rolls,
    Chance,
}

pub struct Gui {
    pub(crate) shared: Arc<Shared>,
    pub(crate) p: Project,
    pub(crate) dirty: bool,
    state_rev: u64,
    pub(crate) lib: Arc<Library>,
    lib_rev: u64,
    pub(crate) lower_paths: Vec<String>,
    pub(crate) favorites: HashSet<String>,

    pub(crate) tab: Tab,
    pub(crate) filter: map::Filter,
    pub(crate) filter_open: bool,
    pub(crate) visible: Vec<u32>,
    pub(crate) mask: Vec<bool>,
    pub(crate) points: Vec<[f32; 2]>,
    pub(crate) grid: map::Grid,
    pub(crate) view: map::View,

    pub(crate) selected: Option<u32>,
    pub(crate) sim: SimList,
    pub(crate) history: Vec<u32>,
    pub(crate) hist_pos: usize,
    pub(crate) hot_swap: Option<HotSwap>,
    pub(crate) slot_sims: [Option<SimList>; NUM_SLOTS],
    pub(crate) pending_triggers: Vec<usize>,

    pub(crate) playground: Option<combine::Playground>,
    pub(crate) seq_mode: SeqMode,
    pub(crate) paint: Option<Paint>,
    pub(crate) sample_editor: Option<usize>,
    pub(crate) overviews: [(String, Vec<f32>); NUM_SLOTS],
    pub(crate) last_hits: [(u32, Instant); NUM_SLOTS],
    last_midi: (u32, Instant),

    pub(crate) folders_open: bool,
    pub(crate) presets_open: bool,
    pub(crate) save_open: bool,
    pub(crate) preset_search: String,
    pub(crate) preset_keep_kit: bool,
    pub(crate) user_presets: Vec<String>,
    pub(crate) factory_idx: Option<usize>,
    pub(crate) folder_input: String,
    pub(crate) folder_tx: Sender<String>,
    folder_rx: Receiver<String>,
    pub(crate) status: Option<(String, Instant)>,
    status_tx: Sender<String>,
    status_rx: Receiver<String>,
    pub(crate) rng: fastrand::Rng,
    was_scanning: bool,
    /// Undo history: earlier states, most recent last.
    undo: Vec<Project>,
    redo: Vec<Project>,
    /// The project as last handed to the engine.
    committed: Project,
    last_edit: Option<Instant>,
    /// Bumped whenever the set or position of points on the map changes.
    pub(crate) points_rev: u64,
    pub(crate) map_cache: Option<map::MapCache>,
    /// Soft sprites the chart is drawn with: a round point and a soft glow.
    pub(crate) sprites: Option<(egui::TextureHandle, egui::TextureHandle)>,
    pub(crate) cat_counts: [u32; 9],
}

pub fn create(state: Arc<EguiState>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    create_egui_editor(
        state,
        Gui::new(shared),
        |ctx, gui| {
            setup_style(ctx);
            // This runs once per window, while the Gui lives on across them. Textures belong to
            // the window they were made in, so neither the sprites nor meshes that use them may
            // be carried over.
            gui.sprites = None;
            gui.map_cache = None;
        },
        |ctx, _setter, gui| gui.update(ctx),
    )
}

/// Whether dragging the kit out can lead anywhere. The kit is written as a Bitwig Studio
/// preset; nih-plug does not tell a plugin which host it is in, so this goes by the name of the
/// process the plugin was loaded into (Bitwig's plugin hosts carry its name). The standalone
/// keeps the tab: its window can sit next to Bitwig.
fn kit_drag_available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        let exe = std::env::current_exe().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
        let name = exe.rsplit(['/', '\\']).next().unwrap_or("");
        exe.is_empty() || exe.contains("bitwig") || name.starts_with("taygete")
    })
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!("../../assets/Inter.ttf"))),
    );
    fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "Inter".to_owned());
    fonts.font_data.insert(
        "PlexMono".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!("../../assets/PlexMono.ttf"))),
    );
    fonts.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "PlexMono".to_owned());
    ctx.set_fonts(fonts);
    // Dialogs are sheets of the same putty as the faceplate, printed in ink.
    let mut v = egui::Visuals::light();
    v.panel_fill = PLATE;
    v.window_fill = PLATE_HI;
    v.window_stroke = stroke(1.0, PLATE_LO);
    v.extreme_bg_color = Color32::from_rgb(250, 247, 240);
    v.faint_bg_color = alpha(Color32::BLACK, 0.04);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.fg_stroke.color = INK;
    }
    v.widgets.noninteractive.bg_stroke = stroke(1.0, PLATE_LO);
    v.widgets.inactive.bg_fill = PLATE;
    v.widgets.inactive.weak_bg_fill = PLATE;
    v.widgets.hovered.bg_fill = Color32::from_rgb(226, 220, 206);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(226, 220, 206);
    v.widgets.active.bg_fill = PLATE_LO;
    v.widgets.active.weak_bg_fill = PLATE_LO;
    v.selection.bg_fill = alpha(ACCENT, 0.30);
    v.selection.stroke = stroke(1.0, ACCENT);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(6.0, 5.0);
        s.interaction.tooltip_delay = 0.4;
        for (style, id) in s.text_styles.iter_mut() {
            id.size = match style {
                egui::TextStyle::Heading => 17.0,
                egui::TextStyle::Small => 11.5,
                _ => 13.5,
            };
        }
    });
}

impl Gui {
    pub fn new(shared: Arc<Shared>) -> Self {
        let (folder_tx, folder_rx) = unbounded();
        let (status_tx, status_rx) = unbounded();
        let now = Instant::now();
        let project = shared.project.read().clone();
        library::global().auto_scan_once();
        Self {
            committed: project.clone(),
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            points_rev: 0,
            map_cache: None,
            sprites: None,
            cat_counts: [0; 9],
            p: project,
            shared,
            dirty: false,
            state_rev: 0,
            lib: Arc::new(Library::default()),
            lib_rev: 0,
            lower_paths: Vec::new(),
            favorites: HashSet::new(),
            tab: Tab::Browse,
            filter: map::Filter::default(),
            filter_open: false,
            visible: Vec::new(),
            mask: Vec::new(),
            points: Vec::new(),
            grid: map::Grid::default(),
            view: map::View::default(),
            selected: None,
            sim: SimList::default(),
            history: Vec::new(),
            hist_pos: 0,
            hot_swap: None,
            slot_sims: Default::default(),
            pending_triggers: Vec::new(),
            playground: None,
            seq_mode: SeqMode::Notes,
            paint: None,
            sample_editor: None,
            overviews: Default::default(),
            last_hits: [(0, now); NUM_SLOTS],
            last_midi: (0, now),
            folders_open: false,
            presets_open: false,
            save_open: false,
            preset_search: String::new(),
            preset_keep_kit: true,
            user_presets: Vec::new(),
            factory_idx: None,
            folder_input: String::new(),
            folder_tx,
            folder_rx,
            status: None,
            status_tx,
            status_rx,
            rng: fastrand::Rng::new(),
            was_scanning: false,
        }
    }

    pub(crate) fn set_status(&mut self, s: impl Into<String>) {
        self.status = Some((s.into(), Instant::now()));
    }

    pub(crate) fn touch(&mut self) {
        self.dirty = true;
    }

    /// Picks up external changes: host state restores and library rescans.
    fn sync(&mut self) {
        let h = library::global();
        let rev = self.shared.state_rev.load(Ordering::Acquire);
        if rev != self.state_rev {
            self.state_rev = rev;
            self.p = self.shared.project.read().clone();
            self.slot_sims = Default::default();
            self.hot_swap = None;
            self.playground = None;
            self.committed = self.p.clone();
            self.undo.clear();
            self.redo.clear();
            self.last_edit = None;
        }
        let lrev = h.revision();
        if lrev != self.lib_rev {
            self.lib_rev = lrev;
            let selected_path = self.selected.and_then(|i| self.lib.samples.get(i as usize)).map(|s| s.path.clone());
            self.lib = h.get();
            self.lower_paths = self
                .lib
                .samples
                .iter()
                .map(|s| {
                    let root = self.lib.roots.get(s.root as usize).map(|r| r.as_str()).unwrap_or("");
                    s.path.strip_prefix(root).unwrap_or(&s.path).to_lowercase()
                })
                .collect();
            self.favorites = h.config.lock().favorites.clone();
            self.selected = selected_path.and_then(|p| self.lib.index_of(&p)).map(|i| i as u32);
            self.sim = SimList::default();
            self.slot_sims = Default::default();
            self.history.clear();
            self.hist_pos = 0;
            // Everything below holds indices into the old library; none may survive.
            self.visible.clear();
            self.mask.clear();
            self.filter.roots_off.clear();
            if self.playground.take().is_some() {
                self.set_status("The library changed, so the combiner was closed (your kit and beat were kept).");
            }
            self.rebuild_points();
            self.refilter();
            // First run with a library but an empty kit: build one so there is sound right away.
            if !self.lib.is_empty() && self.p.slots.iter().all(|s| s.sample.is_none()) {
                self.random_kit(true);
            }
        }
        let scanning = h.is_scanning();
        if self.was_scanning && !scanning {
            let msg = h.scan_status().message;
            self.set_status(msg);
        }
        self.was_scanning = scanning;
        while let Ok(path) = self.folder_rx.try_recv() {
            self.add_folder(&path);
        }
        while let Ok(msg) = self.status_rx.try_recv() {
            self.set_status(msg);
        }
    }

    pub(crate) fn add_folder(&mut self, path: &str) {
        let path = path.trim().trim_end_matches('/').to_string();
        if path.is_empty() {
            return;
        }
        if !std::path::Path::new(&path).is_dir() {
            self.set_status(format!("Not a folder: {path}"));
            return;
        }
        let h = library::global();
        {
            let mut c = h.config.lock();
            if !c.roots.contains(&path) {
                c.roots.push(path);
            }
        }
        h.save_config();
        h.start_scan(false);
    }

    /// Writes pending edits back to the shared project and hands them to the engine.
    fn commit(&mut self) {
        if self.dirty {
            self.dirty = false;
            if self.p != self.committed {
                // Edits that follow each other closely (a knob drag) form one undo step.
                let new_gesture = self.last_edit.map(|t| t.elapsed().as_secs_f32() > 0.6).unwrap_or(true);
                if new_gesture {
                    self.undo.push(self.committed.clone());
                    if self.undo.len() > 100 {
                        self.undo.remove(0);
                    }
                    self.redo.clear();
                }
                self.last_edit = Some(Instant::now());
                self.committed = self.p.clone();
            }
            *self.shared.project.write() = self.p.clone();
            self.shared.publish(&self.p);
        }
        for slot in self.pending_triggers.drain(..) {
            self.shared.engine.send(Command::Trigger { slot, vel: 0.85 });
        }
    }

    fn restore(&mut self, project: Project) {
        self.p = project;
        self.committed = self.p.clone();
        self.last_edit = None;
        self.slot_sims = Default::default();
        self.hot_swap = None;
        self.playground = None;
        *self.shared.project.write() = self.p.clone();
        self.shared.publish(&self.p);
    }

    pub(crate) fn undo(&mut self) {
        // Anything not yet committed this frame is part of what gets undone.
        if let Some(prev) = self.undo.pop() {
            self.redo.push(self.p.clone());
            self.restore(prev);
            self.set_status("Undone.");
        }
    }

    pub(crate) fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(self.p.clone());
            self.restore(next);
            self.set_status("Redone.");
        }
    }

    /// The tempo the beat actually plays at.
    pub(crate) fn current_tempo(&self) -> f32 {
        if self.shared.engine.host_tempo.load(Ordering::Relaxed) {
            self.shared.engine.tempo()
        } else {
            self.p.tempo
        }
    }

    /// The project as it should be exported: at the tempo it is heard at.
    fn export_project(&self) -> Project {
        let mut p = self.p.clone();
        p.tempo = self.current_tempo();
        p
    }

    // --- Selection, similarity, history ---------------------------------------------------

    pub(crate) fn make_sim(&self, anchor: u32) -> SimList {
        let mut items = vec![anchor];
        items.extend(self.lib.nearest(anchor as usize, &self.visible, SIM_LEN));
        SimList { items, pos: 0 }
    }

    /// Selects a sample: auditions it (or hot-swaps it into a slot) and updates the lists.
    pub(crate) fn select(&mut self, idx: u32, rebuild_sim: bool, record: bool) {
        if idx as usize >= self.lib.len() {
            return;
        }
        self.selected = Some(idx);
        if let Some(hs) = &self.hot_swap {
            let slot = hs.slot;
            self.load_into_slot(slot, idx as usize);
            if !self.shared.engine.is_running() {
                self.pending_triggers.push(slot);
            }
        } else {
            self.shared.preview(&self.lib.samples[idx as usize].path);
        }
        if record && self.history.last() != Some(&idx) {
            self.history.push(idx);
            if self.history.len() > 200 {
                self.history.remove(0);
            }
            self.hist_pos = self.history.len() - 1;
        }
        if rebuild_sim {
            self.sim = self.make_sim(idx);
        }
    }

    pub(crate) fn step_sim(&mut self, delta: i32) {
        if self.sim.items.is_empty() {
            if let Some(s) = self.selected {
                self.sim = self.make_sim(s);
            } else {
                return;
            }
        }
        let n = self.sim.items.len() as i32;
        let pos = (self.sim.pos as i32 + delta).clamp(0, n - 1) as usize;
        if pos != self.sim.pos {
            self.sim.pos = pos;
            let idx = self.sim.items[pos];
            self.select(idx, false, true);
        }
    }

    pub(crate) fn refresh_sim(&mut self) {
        if let Some(s) = self.selected {
            self.sim = self.make_sim(s);
        }
    }

    pub(crate) fn history_step(&mut self, delta: i32) {
        if self.history.is_empty() {
            return;
        }
        let pos = (self.hist_pos as i32 + delta).clamp(0, self.history.len() as i32 - 1) as usize;
        if pos != self.hist_pos {
            self.hist_pos = pos;
            let idx = self.history[pos];
            self.select(idx, false, false);
            if let Some(p) = self.sim.items.iter().position(|&i| i == idx) {
                self.sim.pos = p;
            }
        }
    }

    pub(crate) fn toggle_favorite(&mut self, idx: u32) {
        let path = self.lib.samples[idx as usize].path.clone();
        if library::global().toggle_favorite(&path) {
            self.favorites.insert(path);
        } else {
            self.favorites.remove(&path);
        }
        if self.filter.favorites {
            self.refilter();
        }
    }

    // --- Slots ------------------------------------------------------------------------------

    pub(crate) fn slot_color(&self, slot: usize) -> Color32 {
        cat_color(self.p.slots[slot].sample.as_ref().map(|s| s.category).unwrap_or(SLOT_ROLES[slot]))
    }

    pub(crate) fn slot_lib_index(&self, slot: usize) -> Option<u32> {
        self.p.slots[slot].sample.as_ref().and_then(|s| self.lib.index_of(&s.path)).map(|i| i as u32)
    }

    pub(crate) fn wander_pool_for(&self, idx: usize) -> Vec<String> {
        let cat = self.lib.samples[idx].category;
        let same: Vec<u32> =
            (0..self.lib.len() as u32).filter(|&i| self.lib.samples[i as usize].category == cat).collect();
        self.lib.nearest(idx, &same, 8).into_iter().map(|i| self.lib.samples[i as usize].path.clone()).collect()
    }

    pub(crate) fn load_into_slot(&mut self, slot: usize, idx: usize) {
        if idx >= self.lib.len() {
            return;
        }
        let sref = presets::sample_ref(&self.lib, idx);
        let pool = if self.p.slots[slot].wander > 0.0 { self.wander_pool_for(idx) } else { Vec::new() };
        let s = &mut self.p.slots[slot];
        if s.sample.as_ref().map(|x| x.path != sref.path).unwrap_or(true) {
            s.start = 0.0;
            s.end = 1.0;
            s.fade_in = 0.0;
            s.fade_out = 0.0;
        }
        s.sample = Some(sref);
        s.wander_pool = pool;
        self.dirty = true;
    }

    fn ensure_slot_sim(&mut self, slot: usize) -> bool {
        let Some(cur) = self.slot_lib_index(slot) else { return false };
        let ok = matches!(&self.slot_sims[slot], Some(l) if l.items.get(l.pos) == Some(&cur));
        if !ok {
            self.slot_sims[slot] = Some(self.make_sim(cur));
        }
        true
    }

    /// Moves a slot along its own similarity list.
    pub(crate) fn slot_step(&mut self, slot: usize, delta: i32, audition: bool) {
        if !self.ensure_slot_sim(slot) {
            return;
        }
        let list = self.slot_sims[slot].as_mut().unwrap();
        let pos = (list.pos as i32 + delta).clamp(0, list.items.len() as i32 - 1) as usize;
        if pos == list.pos {
            return;
        }
        list.pos = pos;
        let idx = list.items[pos] as usize;
        self.load_into_slot(slot, idx);
        if audition && !self.shared.engine.is_running() {
            self.pending_triggers.push(slot);
        }
    }

    /// Moves every unlocked slot along its similarity list at once.
    pub(crate) fn kit_step(&mut self, delta: i32) {
        for slot in 0..NUM_SLOTS {
            if !self.p.slots[slot].lock {
                self.slot_step(slot, delta, false);
            }
        }
    }

    /// Fills unlocked slots with random samples of their category from the filtered set.
    pub(crate) fn random_kit(&mut self, only_empty: bool) {
        if self.visible.is_empty() {
            return;
        }
        for slot in 0..NUM_SLOTS {
            let s = &self.p.slots[slot];
            if s.lock || (only_empty && s.sample.is_some()) {
                continue;
            }
            let cat = s.sample.as_ref().map(|x| x.category).unwrap_or(SLOT_ROLES[slot]);
            // Prefer punchy one-shots when building a kit from scratch.
            let good: Vec<u32> = self
                .visible
                .iter()
                .copied()
                .filter(|&i| {
                    let m = &self.lib.samples[i as usize];
                    m.category == cat && (cat == Category::Fx || cat == Category::Cymbal || m.length < 2.5)
                })
                .collect();
            let pick = if good.is_empty() {
                presets::random_of_category(&self.lib, &self.visible, cat, &mut self.rng)
            } else {
                Some(good[self.rng.usize(0..good.len())] as usize)
            };
            if let Some(i) = pick {
                self.load_into_slot(slot, i);
                self.slot_sims[slot] = None;
            }
        }
    }

    pub(crate) fn begin_hot_swap(&mut self, slot: usize) {
        if self.playground.is_some() {
            self.set_status("Hot swap is not available inside the combiner — pick samples from its lists instead.");
            return;
        }
        self.cancel_hot_swap();
        self.hot_swap = Some(HotSwap { slot, backup: self.p.slots[slot].clone() });
        self.tab = Tab::Browse;
        if let Some(i) = self.slot_lib_index(slot) {
            self.selected = Some(i);
            self.sim = self.make_sim(i);
            self.view.focus_on(self.points[i as usize]);
        }
    }

    pub(crate) fn cancel_hot_swap(&mut self) {
        if let Some(hs) = self.hot_swap.take() {
            // Only what hot swapping changes is put back; volume, mute and knob edits made in
            // the meantime stay.
            let s = &mut self.p.slots[hs.slot];
            s.sample = hs.backup.sample;
            s.wander_pool = hs.backup.wander_pool;
            s.start = hs.backup.start;
            s.end = hs.backup.end;
            s.fade_in = hs.backup.fade_in;
            s.fade_out = hs.backup.fade_out;
            self.slot_sims[hs.slot] = None;
            self.dirty = true;
        }
    }

    pub(crate) fn overview(&mut self, slot: usize) -> &[f32] {
        let path = self.p.slots[slot].sample.as_ref().map(|s| s.path.clone()).unwrap_or_default();
        if self.overviews[slot].0 != path {
            let peaks = if path.is_empty() {
                Vec::new()
            } else {
                library::global().store.get(&path).map(|d| d.overview(160)).unwrap_or_default()
            };
            self.overviews[slot] = (path, peaks);
        }
        &self.overviews[slot].1
    }

    // --- Presets and export -----------------------------------------------------------------

    pub(crate) fn load_factory(&mut self, i: usize) {
        // Loading a preset is a decision of its own; it ends any playground session.
        self.playground = None;
        let i = i % presets::FACTORY.len();
        presets::apply_factory(&mut self.p, &presets::FACTORY[i]);
        self.factory_idx = Some(i);
        self.random_kit(true);
        self.dirty = true;
    }

    pub(crate) fn export_midi(&mut self) {
        let dir = library::data_dir().join("exports");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{}.mid", self.p.name.replace('/', "_")));
        match std::fs::write(&path, presets::beat_to_midi(&self.export_project())) {
            Ok(_) => self.set_status(format!("Beat exported as MIDI: {}", path.display())),
            Err(e) => self.set_status(format!("MIDI export failed: {e}")),
        }
    }

    fn drag_file_name(&self, ext: &str) -> std::path::PathBuf {
        let dir = library::data_dir().join("drag");
        let _ = std::fs::create_dir_all(&dir);
        let name: String =
            self.p.name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
        dir.join(format!("{}.{ext}", if name.trim().is_empty() { "Taygete" } else { name.trim() }))
    }

    /// Starts a drag of the current beat (as a MIDI file) out of the plugin window.
    pub(crate) fn drag_beat_out(&mut self) {
        let path = self.drag_file_name("mid");
        let midi = presets::beat_to_midi(&self.export_project());
        self.drag_out("Beat", move || {
            std::fs::write(&path, midi).map_err(|e| format!("Could not prepare the beat for dragging: {e}"))?;
            Ok(path)
        });
    }

    /// Starts a drag of the current kit as a Bitwig Drum Machine preset.
    pub(crate) fn drag_kit_out(&mut self) {
        let path = self.drag_file_name("bwpreset");
        let project = self.p.clone();
        self.drag_out("Kit", move || {
            let store = &library::global().store;
            let bytes = crate::bitwig::kit_preset(&project, &|p| store.get(p))?;
            std::fs::write(&path, bytes).map_err(|e| format!("Could not write the kit preset: {e}"))?;
            Ok(path)
        });
    }

    /// Prepares a file on a worker thread and hands it to the X11 drag source. One at a time.
    fn drag_out(
        &mut self,
        what: &'static str,
        make: impl FnOnce() -> Result<std::path::PathBuf, String> + Send + 'static,
    ) {
        #[cfg(target_os = "linux")]
        {
            static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if BUSY.swap(true, Ordering::AcqRel) {
                return;
            }
            // Clears the flag however the worker ends, so one failure cannot disable dragging.
            struct Busy;
            impl Drop for Busy {
                fn drop(&mut self) {
                    BUSY.store(false, Ordering::Release);
                }
            }
            let tx = self.status_tx.clone();
            self.set_status(format!("Dragging the {} — drop it in your DAW", what.to_lowercase()));
            std::thread::spawn(move || {
                let _busy = Busy;
                let msg = match make().and_then(|path| crate::dragout::drag_file(&path, None)) {
                    Ok(crate::dragout::DragOutcome::Dropped) => format!("{what} dropped."),
                    Ok(crate::dragout::DragOutcome::Cancelled) => format!("{what} drag cancelled (nothing accepted it)."),
                    Err(e) => e,
                };
                let _ = tx.send(msg);
            });
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = make;
            self.set_status(format!("Dragging the {what} out is only available on Linux/X11 for now."));
        }
    }

    fn write_loop(project: &Project, path: &std::path::Path) -> Result<(), String> {
        let sr = 48000.0;
        let (l, r) = crate::engine::render_loop(Shared::snapshot(project), sr);
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: sr as u32,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        hound::WavWriter::create(path, spec)
            .and_then(|mut w| {
                for (a, b) in l.iter().zip(&r) {
                    w.write_sample((a.clamp(-1.0, 1.0) * 8_388_607.0) as i32)?;
                    w.write_sample((b.clamp(-1.0, 1.0) * 8_388_607.0) as i32)?;
                }
                w.finalize()
            })
            .map_err(|e| format!("Render failed: {e}"))
    }

    /// Renders the beat as a seamless audio loop into the exports folder.
    pub(crate) fn export_wav(&mut self) {
        let dir = library::data_dir().join("exports");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{}.wav", self.p.name.replace('/', "_")));
        let project = self.export_project();
        let tx = self.status_tx.clone();
        self.set_status("Rendering beat…");
        std::thread::spawn(move || {
            let _ = tx.send(match Self::write_loop(&project, &path) {
                Ok(_) => format!("Beat rendered to {}", path.display()),
                Err(e) => e,
            });
        });
    }

    /// Starts a drag of the beat rendered as a seamless audio loop.
    pub(crate) fn drag_audio_out(&mut self) {
        let path = self.drag_file_name("wav");
        let project = self.export_project();
        self.drag_out("Audio loop", move || {
            Self::write_loop(&project, &path)?;
            Ok(path)
        });
    }

    // --- Frame ------------------------------------------------------------------------------

    pub fn update(&mut self, ctx: &egui::Context) {
        self.sync();
        // Decided before any widget runs: Enter and Escape make a text field give up focus
        // during the frame, and must not then also act as shortcuts.
        let typing = ctx.wants_keyboard_input();
        let dialog_open = self.folders_open || self.presets_open || self.save_open || self.sample_editor.is_some();
        let help = take_help(ctx);
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(PLATE)).show(ctx, |ui| {
            let full = ui.max_rect();
            let head = Rect::from_min_max(full.min, pos2(full.right(), full.top() + HEAD_H));
            let status = Rect::from_min_max(pos2(full.left(), full.bottom() - STATUS_H), full.max);
            let deck = Rect::from_min_max(pos2(full.left(), status.top() - DECK_H), pos2(full.right(), status.top()));
            let main = Rect::from_min_max(pos2(full.left(), head.bottom()), pos2(full.right(), deck.top()));
            self.header(ui, head);
            if self.playground.is_some() {
                self.combiner_view(ui, main);
            } else {
                match self.tab {
                    Tab::Browse => self.browse_view(ui, main),
                    Tab::Sound => self.sound_view(ui, main),
                    Tab::Beat => self.beat_view(ui, main),
                }
            }
            self.pad_deck(ui, deck);
            self.status_bar(ui, status, &help);
        });
        self.filter_window(ctx);
        self.folders_window(ctx);
        self.presets_window(ctx);
        self.save_window(ctx);
        self.sample_editor_window(ctx);
        if !typing && !ctx.wants_keyboard_input() {
            self.keys(ctx, dialog_open);
        }
        self.commit();
        ctx.request_repaint();
    }

    fn keys(&mut self, ctx: &egui::Context, dialog_open: bool) {
        let (left, right, up, down, shift, cmd, space, esc, enter) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.modifiers.shift,
                i.modifiers.command,
                i.key_pressed(Key::Space),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Enter),
            )
        });
        let (z, y) = ctx.input(|i| (i.key_pressed(Key::Z), i.key_pressed(Key::Y)));
        if cmd && ((z && shift) || y) {
            self.redo();
        } else if cmd && z {
            self.undo();
        }
        let n = if shift { 5 } else { 1 };
        if left && cmd {
            self.refresh_sim();
        } else if left {
            self.step_sim(-n);
        } else if right {
            self.step_sim(n);
        }
        if up {
            self.history_step(-1);
        }
        if down {
            self.history_step(1);
        }
        if space {
            let e = &self.shared.engine;
            e.playing.store(!e.playing.load(Ordering::Relaxed), Ordering::Relaxed);
        }
        if dialog_open {
            // Escape and Enter belong to the dialog while one is open.
            return;
        }
        if esc {
            if self.hot_swap.is_some() {
                self.cancel_hot_swap();
            } else if self.playground.is_some() {
                self.playground_cancel();
            }
        }
        if enter {
            if self.hot_swap.is_some() {
                self.hot_swap = None;
            } else if self.playground.is_some() {
                self.playground = None;
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let p = ui.painter().clone();
        // A groove sets the header off from the rest of the faceplate.
        p.line_segment([rect.left_bottom() - vec2(0.0, 1.0), rect.right_bottom() - vec2(0.0, 1.0)], stroke(1.0, PLATE_LO));
        p.line_segment([rect.left_bottom(), rect.right_bottom()], stroke(1.0, PLATE_HI));
        screw(&p, pos2(rect.left() + 12.0, rect.top() + 12.0), 0.7);
        screw(&p, pos2(rect.right() - 12.0, rect.top() + 12.0), 2.1);
        let cy = rect.center().y;
        // Keys sit on one line, with what they are printed above them.
        let ky = rect.top() + 27.0;
        let kh = 30.0;
        let ly = rect.top() + 15.0;

        // Logo: the star cluster the plugin is named after.
        let lx = rect.left() + 36.0;
        for (dx, dy, r, c) in [
            (0.0, -6.0, 3.0, Category::Kick),
            (9.0, 2.0, 2.3, Category::Snare),
            (-3.0, 7.0, 2.0, Category::Tom),
            (15.0, -8.0, 1.8, Category::Cymbal),
            (5.0, -1.0, 1.5, Category::Perc),
            (20.0, 5.0, 1.8, Category::Clap),
        ] {
            p.circle_filled(pos2(lx + dx, cy + dy), r + 1.2, INK);
            p.circle_filled(pos2(lx + dx, cy + dy), r, cat_color(c));
        }
        p.text(pos2(lx + 32.0, cy - 5.0), Align2::LEFT_CENTER, "TAYGETE", font(16.0), INK);
        p.text(pos2(lx + 33.0, cy + 11.0), Align2::LEFT_CENTER, "DRUM SAMPLE ATLAS", font(7.0), INK_DIM);

        // Pages.
        let mut x = rect.left() + 176.0;
        legend(&p, pos2(x + 2.0, ly), Align2::LEFT_CENTER, "PAGE");
        let pages = [
            (Some(Tab::Browse), "BROWSE", "Browse: every sample in your library on a chart, arranged by how it sounds."),
            (Some(Tab::Sound), "SOUND", "Sound: one channel strip per pad, plus the kit, master and send effects."),
            (Some(Tab::Beat), "BEAT", "Beat: the step sequencer, accents and groove."),
            (None, "COMBINE", "Combiner: a playground for recombining patterns and samples. Cancel there restores exactly what you had; moving to another page keeps the result."),
        ];
        for (tab, label, tip) in pages {
            // Every key is as wide as its lamp, its label and the same padding.
            let w = 18.0 + p.layout_no_wrap(label.to_string(), font(9.5), INK).size().x + 11.0;
            let r = Rect::from_min_size(pos2(x, ky), vec2(w, kh));
            let resp = ui.interact(r, ui.id().with(("page", label)), Sense::click());
            let active = match tab {
                Some(t) => self.tab == t && self.playground.is_none(),
                None => self.playground.is_some(),
            };
            let fill = if resp.hovered() { Color32::from_rgb(248, 245, 237) } else { PLATE_HI };
            let face = cap(&p, r, 4.0, fill, active || resp.is_pointer_button_down_on());
            led(&p, pos2(face.left() + 10.0, face.center().y), 3.0, if tab.is_some() { ACCENT } else { WARN }, active as u8 as f32);
            p.text(pos2(face.left() + 18.0, face.center().y), Align2::LEFT_CENTER, label, font(9.5), INK);
            if resp.clicked() {
                match tab {
                    // Moving to another page leaves the combiner the way Keep does.
                    Some(t) => {
                        if self.playground.take().is_some() {
                            self.set_status("Left the combiner — what you chose there is kept.");
                        }
                        self.tab = t;
                    }
                    None if self.playground.is_none() => self.playground_enter(),
                    None => {}
                }
            }
            help(ui, &resp, tip);
            x += w + 3.0;
        }
        x += 9.0;

        // Transport.
        let eng = self.shared.engine.clone();
        let host = eng.host_playing.load(Ordering::Relaxed);
        let internal = eng.playing.load(Ordering::Relaxed);
        let r = Rect::from_min_size(pos2(x, ky), vec2(40.0, kh));
        let resp = ui.interact(r, ui.id().with("play"), Sense::click());
        let face = cap(&p, r, 4.0, if resp.hovered() { mix(KEY, Color32::WHITE, 0.12) } else { KEY }, internal || resp.is_pointer_button_down_on());
        draw_icon(
            &p,
            Rect::from_center_size(face.center(), vec2(13.0, 13.0)),
            if internal && !host { Icon::Stop } else { Icon::Play },
            if host || internal { GOOD } else { TEXT },
            true,
        );
        if resp.clicked() && !host {
            eng.playing.store(!internal, Ordering::Relaxed);
        }
        help(ui, &resp, if self.p.midi_only {
            "Play / stop the beat (Space). The kit is set to MIDI in: while the host is playing, only incoming notes play it."
        } else {
            "Play / stop the beat (Space). While the host is playing, Taygete follows the host transport."
        });
        x += 48.0;

        // The display: preset, pattern, tempo.
        let lcd = Rect::from_min_size(pos2(x, rect.top() + 11.0), vec2(262.0, 48.0));
        well(&p, lcd, 4.0, Color32::from_rgb(20, 16, 11));
        let tempo_r = Rect::from_min_max(pos2(lcd.right() - 92.0, lcd.top()), lcd.max);
        p.line_segment(
            [pos2(tempo_r.left(), lcd.top() + 7.0), pos2(tempo_r.left(), lcd.bottom() - 7.0)],
            stroke(1.0, alpha(AMBER, 0.25)),
        );
        p.with_clip_rect(Rect::from_min_max(lcd.min, pos2(tempo_r.left() - 6.0, lcd.bottom()))).text(
            pos2(lcd.left() + 10.0, lcd.top() + 17.0),
            Align2::LEFT_CENTER,
            &self.p.name,
            mono(11.5),
            AMBER,
        );
        let sig = self.p.beat.sig;
        p.text(
            pos2(lcd.left() + 10.0, lcd.bottom() - 13.0),
            Align2::LEFT_CENTER,
            format!(
                "{}/{}  PAT {}  {}",
                sig.num,
                sig.den,
                if self.p.beat.show == 0 { "A" } else { "B" },
                if self.p.midi_only { "MIDI IN" } else { "SEQ" }
            ),
            mono(8.0),
            dim(AMBER, 0.62),
        );
        let resp = ui.interact(tempo_r, ui.id().with("tempo"), Sense::click_and_drag());
        let host_tempo = eng.host_tempo.load(Ordering::Relaxed);
        let tempo = self.current_tempo();
        if resp.dragged() && !host_tempo {
            let fine = ui.input(|i| i.modifiers.shift);
            self.p.tempo = (self.p.tempo - resp.drag_delta().y * if fine { 0.1 } else { 0.5 }).clamp(40.0, 240.0);
            self.dirty = true;
        }
        p.text(pos2(lcd.right() - 10.0, lcd.top() + 17.0), Align2::RIGHT_CENTER, format!("{tempo:.1}"), mono(14.0), AMBER);
        p.text(
            pos2(lcd.right() - 10.0, lcd.bottom() - 13.0),
            Align2::RIGHT_CENTER,
            if host_tempo { "HOST BPM" } else { "BPM" },
            mono(8.0),
            dim(AMBER, 0.62),
        );
        help(ui, &resp, if host_tempo { "Tempo, taken from the host." } else { "Tempo. Drag up/down to change it." });
        x = lcd.right() + 8.0;

        // Preset keys.
        legend(&p, pos2(x + 2.0, ly), Align2::LEFT_CENTER, "PRESET");
        let resp = icon_button(ui, Rect::from_min_size(pos2(x, ky), vec2(22.0, kh)), "preset-prev", Icon::Left, false, ACCENT);
        if resp.clicked() {
            let n = presets::FACTORY.len();
            self.load_factory(self.factory_idx.map(|i| (i + n - 1) % n).unwrap_or(n - 1));
        }
        help(ui, &resp, "Previous factory beat. The kit is kept; only the pattern changes.");
        let resp = icon_button(ui, Rect::from_min_size(pos2(x + 22.0, ky), vec2(22.0, kh)), "preset-next", Icon::Right, false, ACCENT);
        if resp.clicked() {
            self.load_factory(self.factory_idx.map(|i| i + 1).unwrap_or(0));
        }
        help(ui, &resp, "Next factory beat. The kit is kept; only the pattern changes.");
        x += 48.0;
        let resp = button(ui, Rect::from_min_size(pos2(x, ky), vec2(46.0, kh)), "load", "LOAD", self.presets_open, ACCENT);
        if resp.clicked() {
            self.presets_open = !self.presets_open;
            self.user_presets = presets::list_user_presets();
        }
        help(ui, &resp, "Open the preset browser: factory beats and your saved presets.");
        x += 49.0;
        let resp = button(ui, Rect::from_min_size(pos2(x, ky), vec2(46.0, kh)), "save", "SAVE", self.save_open, ACCENT);
        if resp.clicked() {
            self.save_open = !self.save_open;
        }
        help(ui, &resp, "Save the current kit and beat as a preset.");
        x += 46.0 + 10.0;

        // What plays the kit: the built-in sequencer or notes from the host.
        let hits = eng.midi_notes.load(Ordering::Relaxed);
        if hits != self.last_midi.0 {
            self.last_midi = (hits, Instant::now());
        }
        let midi_flash = (1.0 - self.last_midi.1.elapsed().as_secs_f32() / 0.25).clamp(0.0, 1.0);
        legend(&p, pos2(x + 2.0, ly), Align2::LEFT_CENTER, "PLAYED BY");
        let bed = Rect::from_min_size(pos2(x, ky - 2.0), vec2(214.0, kh + 4.0));
        well(&p, bed, 5.0, WELL);
        for (midi, label, w, tip) in [
            (false, "SEQUENCER", 108.0, "Sequencer: the built-in beat plays the kit, in step with the host transport. Incoming notes still play the pads."),
            (true, "MIDI IN", 100.0, "MIDI in: only notes from the host play the kit — C1 to G1, one per pad, velocity-sensitive. The host transport no longer starts the beat; drag Beat into the host to get it as a clip. The light blinks when notes arrive."),
        ] {
            let r = Rect::from_min_size(pos2(if midi { bed.left() + 111.0 } else { bed.left() + 3.0 }, bed.top() + 3.0), vec2(w, kh - 2.0));
            let resp = ui.interact(r, ui.id().with(("source", midi)), Sense::click());
            let on = self.p.midi_only == midi;
            let centre = if on {
                let face = cap(&p, r, 3.0, if midi { AMBER } else { PLATE_HI }, false);
                face.center()
            } else {
                if resp.hovered() {
                    p.rect_filled(r, 3.0, WELL_HI);
                }
                r.center()
            };
            let ink = if on { INK } else if resp.hovered() { TEXT } else { TEXT_DIM };
            if midi {
                // A lighter seat, so the lamp shows on the dark bed as well as on the lit key.
                p.circle_filled(pos2(r.left() + 13.0, centre.y), 6.2, if on { alpha(Color32::BLACK, 0.25) } else { KEY });
                led(&p, pos2(r.left() + 13.0, centre.y), 3.2, GOOD, midi_flash);
                p.text(pos2(centre.x + 8.0, centre.y), Align2::CENTER_CENTER, label, font(10.0), ink);
            } else {
                p.text(centre, Align2::CENTER_CENTER, label, font(10.0), ink);
            }
            if resp.clicked() && !on {
                self.p.midi_only = midi;
                self.touch();
                self.set_status(if midi {
                    "MIDI in: notes C1–G1 from the host play the pads. The host transport no longer starts the beat."
                } else {
                    "Sequencer: the beat plays whenever the host plays."
                });
            }
            help(ui, &resp, tip);
        }
        x = bed.right() + 10.0;

        // Drag tabs: pull the kit and the beat straight into the host.
        legend(&p, pos2(x + 2.0, ly), Align2::LEFT_CENTER, "DRAG TO HOST");
        let kit_r = Rect::from_min_size(pos2(x, ky), vec2(52.0, kh));
        if kit_drag_available() {
            let resp = drag_handle(ui, kit_r, "kit-drag", "Kit");
            if resp.drag_started() {
                self.drag_kit_out();
            } else if resp.clicked() {
                self.set_status("Drag the Kit tab onto a track in Bitwig to get a Drum Machine with this kit.");
            }
            help(ui, &resp, "Drag this onto a track in Bitwig Studio: it becomes a Drum Machine with one Sampler per pad, samples included.");
        } else {
            // The kit goes out as a Bitwig preset, which no other host can take.
            let resp = ui.interact(kit_r, ui.id().with("kit-drag"), Sense::hover());
            p.rect_stroke(kit_r, 4.0, stroke(1.0, alpha(INK_DIM, 0.4)), egui::StrokeKind::Inside);
            p.text(pos2(kit_r.left() + 21.0, kit_r.center().y), Align2::LEFT_CENTER, "Kit", font(10.0), alpha(INK_DIM, 0.55));
            help(ui, &resp, "Kit export writes a Bitwig Studio Drum Machine preset, so it is only available when Taygete runs in Bitwig Studio.");
        }
        x += 55.0;
        let resp = drag_handle(ui, Rect::from_min_size(pos2(x, ky), vec2(58.0, kh)), "beat-drag", "Beat");
        if resp.drag_started() {
            self.drag_beat_out();
        } else if resp.clicked() {
            self.export_midi();
        }
        help(ui, &resp, "Drag this onto a track or clip slot in your DAW to drop the beat as a MIDI clip. Click to save it as a file instead.");
        x += 61.0;
        let resp = drag_handle(ui, Rect::from_min_size(pos2(x, ky), vec2(64.0, kh)), "audio-drag", "Audio");
        if resp.drag_started() {
            self.drag_audio_out();
        } else if resp.clicked() {
            self.export_wav();
        }
        help(ui, &resp, "Drag this onto an audio track to drop the beat as a seamless loop at the current tempo. Click to save it as a WAV file instead.");
        x += 64.0 + 10.0;

        // Undo / redo.
        let resp = icon_button(ui, Rect::from_min_size(pos2(x, ky), vec2(28.0, kh)), "undo", Icon::Undo, false, ACCENT);
        if resp.clicked() {
            self.undo();
        }
        help(ui, &resp, &format!("Undo the last change to the kit or beat (Ctrl+Z). {} step(s) available.", self.undo.len()));
        let resp = icon_button(ui, Rect::from_min_size(pos2(x + 28.0, ky), vec2(28.0, kh)), "redo", Icon::Redo, false, ACCENT);
        if resp.clicked() {
            self.redo();
        }
        help(ui, &resp, &format!("Redo (Ctrl+Shift+Z). {} step(s) available.", self.redo.len()));

        // Output: level knob and a two-column meter.
        let kr = Rect::from_min_size(pos2(rect.right() - 106.0, rect.top() + 7.0), vec2(46.0, 60.0));
        let mut vol = self.p.master.volume;
        let r = knob(ui, kr, "master-vol", &mut vol, 0.0, 1.0, 0.8, ACCENT, "OUT");
        if r.changed() {
            self.p.master.volume = vol;
            self.touch();
        }
        help(ui, &r, &format!("Master volume: {:.0}%", vol * 100.0));
        let meter = Rect::from_min_size(pos2(rect.right() - 52.0, rect.top() + 13.0), vec2(22.0, 44.0));
        well(&p, meter, 3.0, WELL);
        const SEGS: usize = 9;
        for c in 0..2 {
            let v = f32::from_bits(eng.peak[c].load(Ordering::Relaxed));
            let db = (20.0 * v.max(1e-5).log10()).clamp(-48.0, 3.0);
            let lit = ((db + 48.0) / 51.0 * SEGS as f32).round() as usize;
            for s in 0..SEGS {
                let col = if s >= SEGS - 1 { BAD } else if s >= SEGS - 3 { WARN } else { GOOD };
                let seg = Rect::from_min_size(
                    pos2(meter.left() + 4.0 + c as f32 * 8.0, meter.bottom() - 7.0 - s as f32 * 4.3),
                    vec2(6.0, 3.0),
                );
                p.rect_filled(seg, 0.5, if s < lit { col } else { dim(col, 0.22) });
            }
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, rect: Rect, help_text: &str) {
        let p = ui.painter();
        p.rect_filled(rect, 0.0, WELL);
        p.line_segment([rect.left_top(), rect.right_top()], stroke(2.0, alpha(Color32::BLACK, 0.5)));
        let msg = match &self.status {
            Some((s, t)) if t.elapsed().as_secs_f32() < 8.0 && help_text.is_empty() => (s.clone(), AMBER),
            _ => (help_text.to_string(), TEXT_DIM),
        };
        text_clipped(
            ui,
            Rect::from_min_max(rect.min + vec2(12.0, 0.0), rect.max - vec2(330.0, 0.0)),
            &msg.0,
            10.0,
            msg.1,
        );
        let h = library::global();
        let right = if h.is_scanning() {
            let s = h.scan_status();
            if s.total > 0 {
                format!("{}… {} / {}", s.phase, s.done, s.total)
            } else if s.done > 0 {
                format!("{}… {}", s.phase, s.done)
            } else {
                format!("{}…", s.phase)
            }
        } else if self.lib.is_empty() {
            "No samples yet — add a folder".to_string()
        } else {
            let pct = 100.0 * self.visible.len() as f32 / self.lib.len().max(1) as f32;
            format!("{} of {} samples ({:.0}%)", self.visible.len(), self.lib.len(), pct)
        };
        ui.painter().text(
            pos2(rect.right() - 12.0, rect.center().y),
            Align2::RIGHT_CENTER,
            right,
            mono(9.0),
            if h.is_scanning() { AMBER } else { TEXT_DIM },
        );
    }
}
