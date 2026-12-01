//! The editor.

#[cfg(target_os = "linux")]
mod dropin;
mod map;
mod theme;
mod widgets;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::{unbounded, Receiver, Sender};
use nih_plug::prelude::{Editor, Param, ParamSetter};
#[cfg(target_os = "linux")]
use nih_plug::prelude::{GuiContext, ParentWindowHandle};
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, Id, Pos2, Rect, Sense, Shape, Ui};
use nih_plug_egui::{create_egui_editor, EguiState};

use crate::analysis::decode::{is_audio_file, AUDIO_EXTENSIONS};
use crate::analysis::embed::{Atlas, NUM_LAYERS};
use crate::engine::{Command, Viz, MAX_VOICES};
use crate::params::{ChaldeneParams, FilterType, LayerCfg, Mode, Patch, PathDir, Quality, SlideTarget};
use crate::shared::{effective_root, Shared, Status};
use map::{MapArgs, MapView};
use theme::*;
use widgets::*;

pub const WIDTH: u32 = 1240;
pub const HEIGHT: u32 = 800;

const MAP: Rect = Rect { min: pos2(20.0, 66.0), max: pos2(824.0, 602.0) };
const CARDS_TOP: f32 = 618.0;
const CARDS_BOTTOM: f32 = 782.0;
const PANEL_X0: f32 = 846.0;
const PANEL_X1: f32 = 1220.0;
const SECTION_H: f32 = 103.0;
const COLS: f32 = 6.0;

pub struct Gui {
    shared: Arc<Shared>,
    params: Arc<ChaldeneParams>,
    map: MapView,
    dialog_tx: Sender<(usize, PathBuf)>,
    dialog_rx: Receiver<(usize, PathBuf)>,
    last_dir: Option<PathBuf>,
    scrub: Option<usize>,
    /// The section boundary being dragged: layer, and 0 for the left one or 1 for the right.
    edge: Option<(usize, usize)>,
    start: Instant,
    /// One line about whatever is under the pointer, shown along the bottom edge.
    hint: &'static str,
    /// Facts that go in front of the hint (they are not known at compile time).
    hint_lead: String,
    /// The tooltip the pointer is resting on, and since when.
    tip: Option<(&'static str, Instant)>,
    tip_seen: bool,
    #[cfg(target_os = "linux")]
    drop_rx: Receiver<dropin::DropEvent>,
    /// Where files are being dragged over the window, and when that was last heard.
    drop_hover: Option<(Pos2, Instant)>,
    dialog_open: Arc<AtomicBool>,
}

pub fn create(state: Arc<EguiState>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    let (dialog_tx, dialog_rx) = unbounded();
    // If the Solstice factory sounds are around they make a good first place to look.
    let last_dir = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".wine/drive_c/ProgramData/Minuit/Solstice/Sounds/Factory"))
        .filter(|p| p.is_dir());
    #[cfg(target_os = "linux")]
    let (drop_tx, drop_rx) = unbounded();
    let gui = Gui {
        #[cfg(target_os = "linux")]
        drop_rx,
        drop_hover: None,
        params: shared.params.clone(), shared, map: MapView::new(), dialog_tx, dialog_rx, last_dir, scrub: None, edge: None, start: Instant::now(), hint: "", hint_lead: String::new(), tip: None, tip_seen: false, dialog_open: Arc::new(AtomicBool::new(false)) };
    let inner = create_egui_editor(
        state,
        gui,
        |ctx, gui| {
            install(ctx);
            gui.map.forget_textures();
        },
        |ctx, setter, gui| gui.update(ctx, setter),
    )?;
    #[cfg(target_os = "linux")]
    return Some(Box::new(WithDrops { inner, tx: drop_tx }));
    #[cfg(not(target_os = "linux"))]
    Some(inner)
}

/// The egui editor plus a watcher for files dropped onto its window.
#[cfg(target_os = "linux")]
struct WithDrops {
    inner: Box<dyn Editor>,
    tx: Sender<dropin::DropEvent>,
}

#[cfg(target_os = "linux")]
impl Editor for WithDrops {
    fn spawn(&self, parent: ParentWindowHandle, context: Arc<dyn GuiContext>) -> Box<dyn std::any::Any + Send> {
        let handle = self.inner.spawn(parent, context);
        let guard = match parent {
            ParentWindowHandle::X11Window(id) => dropin::watch(id, self.tx.clone()),
            _ => None,
        };
        // The watcher goes first when the editor closes.
        Box::new((guard, handle))
    }
    fn size(&self) -> (u32, u32) {
        self.inner.size()
    }
    fn set_scale_factor(&self, factor: f32) -> bool {
        self.inner.set_scale_factor(factor)
    }
    fn param_value_changed(&self, id: &str, normalized_value: f32) {
        self.inner.param_value_changed(id, normalized_value)
    }
    fn param_modulation_changed(&self, id: &str, modulation_offset: f32) {
        self.inner.param_modulation_changed(id, modulation_offset)
    }
    fn param_values_changed(&self) {
        self.inner.param_values_changed()
    }
}

fn col_x(k: f32) -> f32 {
    PANEL_X0 + (PANEL_X1 - PANEL_X0) / COLS * (k + 0.5)
}

use jupiter_common::gui::set_param as set;

impl Gui {
    fn update(&mut self, ctx: &egui::Context, setter: &ParamSetter) {
        self.shared.wake();
        let before = self.params.patch.read().clone();
        let mut patch = before.clone();
        patch.sanitize();
        while let Ok((slot, path)) = self.dialog_rx.try_recv() {
            self.last_dir = path.parent().map(|p| p.to_path_buf());
            load_into(&mut patch, slot, &path);
        }
        #[cfg(target_os = "linux")]
        while let Ok(ev) = self.drop_rx.try_recv() {
            match ev {
                dropin::DropEvent::Hover(p) => self.drop_hover = p.map(|(x, y)| (pos2(x, y), Instant::now())),
                dropin::DropEvent::Drop(files, (x, y)) => {
                    self.drop_hover = None;
                    // The first file goes where it was dropped, any others into the layers after it.
                    let mut slot = drop_slot(pos2(x, y), &patch);
                    for path in files.iter().filter(|p| is_audio_file(p)) {
                        let Some(i) = slot else { break };
                        self.last_dir = path.parent().map(|p| p.to_path_buf());
                        load_into(&mut patch, i, path);
                        slot = (i + 1..NUM_LAYERS).find(|&k| is_free(&patch, k));
                    }
                }
            }
        }
        // A drag that left without saying so is forgotten after a moment.
        if self.drop_hover.map(|(_, at)| at.elapsed().as_secs_f32() > 1.5).unwrap_or(false) {
            self.drop_hover = None;
        }
        let atlas = self.shared.engine.atlas();
        let viz = *self.shared.engine.viz.lock();
        let status = self.shared.status.lock().clone();
        let mode = self.params.mode.value();
        let accent = mode_colour(mode);

        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BG)).show(ctx, |ui| {
            self.hint = "";
            self.hint_lead.clear();
            self.tip_seen = false;
            self.header(ui, setter, &mut patch, &viz, mode, accent);
            let ranges = std::array::from_fn(|l| atlas.section(l, patch.layers[l].region));
            let mut args = MapArgs {
                atlas: &atlas,
                viz: &viz,
                params: &self.params,
                setter,
                shared: &self.shared,
                patch: &mut patch,
                status: &status,
                ranges,
                mode,
                accent,
                time: self.start.elapsed().as_secs_f64(),
            };
            self.map.show(ui, MAP, &mut args);
            if let Some(h) = self.map.hint {
                self.hint = h;
            } else if ui.rect_contains_pointer(MAP) {
                self.hint = match mode {
                    Mode::Path => "Drag a diamond to reshape the path, double-click to add or remove one. Click elsewhere to play. Wheel zooms, right-drag pans.",
                    Mode::Drift => "Click to start a voice drifting from there. Wheel zooms, right-drag pans.",
                    _ => "Click or drag to play. Wheel zooms, right-drag pans.",
                };
            }
            self.cards(ui, setter, &mut patch, &atlas, &viz, &status);
            self.panel(ui, setter, mode, accent);
            if !self.tip_seen {
                self.tip = None;
            }
            // Files being dragged over the window: show where they would land.
            if let Some((at, _)) = self.drop_hover {
                let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("drop")));
                match drop_slot(at, &patch) {
                    Some(i) => {
                        let r = card_rect(i);
                        p.rect_stroke(r, 3.0, stroke(2.0, LAYER[i]), egui::StrokeKind::Outside);
                        p.rect_filled(r, 3.0, alpha(LAYER[i], 0.12));
                        if MAP.contains(at) {
                            p.rect_stroke(MAP, 2.0, stroke(1.5, alpha(LAYER[i], 0.8)), egui::StrokeKind::Inside);
                        }
                        self.hint = match i {
                            0 => "Drop to load into layer A.",
                            1 => "Drop to load into layer B.",
                            2 => "Drop to load into layer C.",
                            _ => "Drop to load into layer D.",
                        };
                    }
                    None => self.hint = "All four layers are in use. Drop onto a layer card to replace its sample.",
                }
                ui.ctx().request_repaint();
            }
            let line = format!("{}{}", self.hint_lead, self.hint);
            text(ui.painter(), pos2(MAP.min.x, HEIGHT as f32 - 9.0), Align2::LEFT_CENTER, &line, body(9.5), TEXT_DIM, 0.3);
        });

        if patch != before {
            {
                // If the host restored a state during this frame, that wins over the edit.
                let mut current = self.params.patch.write();
                if *current == before {
                    *current = patch;
                }
            }
            self.shared.push_cfg();
        }
        // Animate while something moves; otherwise a slow tick is enough to notice new state.
        if status.busy || viz.preview.is_some() || viz.voices.iter().any(|v| v.active) || ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(66));
        }
    }

    // ---------------------------------------------------------------- header

    fn header(&mut self, ui: &mut Ui, setter: &ParamSetter, patch: &mut Patch, viz: &Viz, mode: Mode, accent: Color32) {
        let p = ui.painter().clone();
        let r = text(&p, pos2(20.0, 30.0), Align2::LEFT_CENTER, "Chaldene", display(40.0), TEXT, 0.2);
        caps(&p, pos2(r.max.x + 14.0, 37.0), Align2::LEFT_CENTER, "spectral cartography", 8.5, TEXT_FAINT);

        // Modes, right-aligned to the chart.
        let tab_w = 92.0;
        let modes = [(Mode::Static, "static"), (Mode::Orbit, "orbit"), (Mode::Path, "path"), (Mode::Drift, "drift")];
        for (i, (m, name)) in modes.iter().enumerate() {
            let x0 = MAP.max.x - tab_w * (modes.len() - i) as f32;
            let rect = Rect::from_min_size(pos2(x0, 14.0), vec2(tab_w, 36.0));
            let resp = hit(ui, ("mode", i), rect);
            let on = *m == mode;
            let col = if on { mode_colour(*m) } else if resp.hovered() { TEXT } else { TEXT_DIM };
            let g = pos2(x0 + 20.0, 32.0);
            mode_glyph(&p, g, *m, col);
            caps(&p, pos2(x0 + 36.0, 32.0), Align2::LEFT_CENTER, name, 10.0, col);
            if on {
                p.line_segment([pos2(x0 + 10.0, 49.0), pos2(x0 + tab_w - 8.0, 49.0)], stroke(1.2, col));
                p.circle_filled(g, 11.0, glow(col, 0.12));
            }
            if resp.hovered() {
                self.hint = match m {
                    Mode::Static => "Static: voices sit at the cursor.",
                    Mode::Orbit => "Orbit: voices circle the cursor.",
                    Mode::Path => "Path: voices travel along a route you draw.",
                    Mode::Drift => "Drift: voices follow the sample's own timeline from where they start.",
                };
            }
            if resp.clicked() && !on {
                set(setter, &self.params.mode, *m);
            }
        }
        p.line_segment([pos2(20.0, 57.0), pos2(PANEL_X1, 57.0)], stroke(1.0, LINE_SOFT));

        // Voices.
        let mut levels: Vec<f32> = viz.voices.iter().filter(|v| v.active).map(|v| v.level.clamp(0.0, 1.0).sqrt()).collect();
        levels.truncate(MAX_VOICES);
        for i in 0..MAX_VOICES {
            let c = pos2(PANEL_X0 + 4.0 + i as f32 * 9.0, 32.0);
            match levels.get(i) {
                Some(level) => {
                    p.circle_filled(c, 2.4, mix(accent, Color32::WHITE, 0.3));
                    p.circle_filled(c, 6.0, glow(accent, 0.35 * level));
                }
                None => {
                    p.circle_filled(c, 1.3, TEXT_FAINT);
                }
            }
        }
        if ui.rect_contains_pointer(Rect::from_min_max(pos2(PANEL_X0 - 4.0, 22.0), pos2(PANEL_X0 + 150.0, 42.0))) {
            self.hint = "Voices in use, of sixteen.";
        }
        // Switches.
        let (clicked, r) = toggle(ui, "panic", pos2(PANEL_X1, 32.0), "panic", false, BAD);
        if clicked {
            self.shared.engine.send(Command::Panic);
        }
        if ui.rect_contains_pointer(r) {
            self.hint = "Panic: stop all sound at once.";
        }
        self.tooltip(ui, r, "Stops all sound at once: every note, the sample audition and the reverb tail.");
        let (clicked, r) = toggle(ui, "click", pos2(r.min.x - 12.0, 32.0), "click", patch.click_to_play, accent);
        if clicked {
            patch.click_to_play = !patch.click_to_play;
        }
        if ui.rect_contains_pointer(r) {
            self.hint = "Click: play a note when the chart is clicked. Off: the mouse only moves the cursor.";
        }
        self.tooltip(ui, r, "On: clicking or dragging on the chart plays middle C there.\nOff: the mouse only moves the cursor, for playing from a keyboard.");
        let (clicked, r) = toggle(ui, "threads", pos2(r.min.x - 12.0, 32.0), "threads", patch.show_threads, accent);
        if clicked {
            patch.show_threads = !patch.show_threads;
        }
        if ui.rect_contains_pointer(r) {
            self.hint = "Threads: join slices that follow each other in time.";
        }
        self.tooltip(ui, r, "Draws a thin line between slices that follow each other in time, so you can see how each sample travels across the chart.");
    }

    /// A small note under a control, once the pointer has rested on it for a moment.
    fn tooltip(&mut self, ui: &Ui, anchor: Rect, tip: &'static str) {
        if !ui.rect_contains_pointer(anchor) {
            return;
        }
        self.tip_seen = true;
        let since = match self.tip {
            Some((t, at)) if t == tip => at,
            _ => {
                let now = Instant::now();
                self.tip = Some((tip, now));
                now
            }
        };
        if since.elapsed() < std::time::Duration::from_millis(350) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
            return;
        }
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("tip")));
        let galley = p.layout(tip.to_owned(), body(12.5), TEXT, 330.0);
        let size = galley.size() + vec2(24.0, 18.0);
        let x = (anchor.center().x - size.x * 0.5).clamp(8.0, WIDTH as f32 - size.x - 8.0);
        let rect = Rect::from_min_size(pos2(x, anchor.max.y + 8.0), size);
        p.rect_filled(rect, 4.0, BG_RAISED);
        p.rect_stroke(rect, 4.0, stroke(1.0, LINE), egui::StrokeKind::Inside);
        p.galley(rect.min + vec2(12.0, 9.0), galley, TEXT);
    }

    // ---------------------------------------------------------------- layers

    fn cards(&mut self, ui: &mut Ui, setter: &ParamSetter, patch: &mut Patch, atlas: &Atlas, viz: &Viz, status: &Status) {
        // A scrub ends when the button comes up, whatever has happened to its card meanwhile.
        if self.scrub.is_some() && !ui.input(|i| i.pointer.primary_down()) {
            setter.end_set_parameter(&self.params.cursor_x);
            setter.end_set_parameter(&self.params.cursor_y);
            self.shared.engine.send(Command::NoteOff { note: 60 });
            self.scrub = None;
        }
        if self.edge.is_some() && !ui.input(|i| i.pointer.primary_down()) {
            self.edge = None;
        }
        for i in 0..NUM_LAYERS {
            let rect = card_rect(i);
            let col = LAYER[i];
            let layer = atlas.layers[i].as_ref();
            let has_path = !patch.layers[i].path.is_empty();
            let p = ui.painter().clone();

            if layer.is_none() && !has_path {
                // An empty slot.
                let resp = hit(ui, ("card-empty", i), rect);
                let hot = resp.hovered();
                p.rect_stroke(rect, 3.0, stroke(1.0, if hot { alpha(col, 0.5) } else { LINE_SOFT }), egui::StrokeKind::Inside);
                text(&p, pos2(rect.min.x + 12.0, rect.min.y + 16.0), Align2::LEFT_CENTER, LAYER_NAME[i], body_medium(12.0), alpha(col, if hot { 0.9 } else { 0.4 }), 0.0);
                let c = rect.center();
                p.circle_stroke(c - vec2(0.0, 6.0), 11.0, stroke(1.0, if hot { col } else { TEXT_FAINT }));
                let pc = if hot { col } else { TEXT_DIM };
                p.line_segment([c - vec2(5.0, 6.0), c + vec2(5.0, -6.0)], stroke(1.0, pc));
                p.line_segment([c - vec2(0.0, 11.0), c - vec2(0.0, 1.0)], stroke(1.0, pc));
                caps(&p, c + vec2(0.0, 18.0), Align2::CENTER_CENTER, "load sample", 9.0, if hot { TEXT } else { TEXT_FAINT });
                if hot {
                    self.hint = "Load a sample into this layer. All layers share the chart.";
                }
                if resp.clicked() {
                    self.open_dialog(i);
                }
                continue;
            }

            let muted = patch.layers[i].mute;
            p.rect_filled(rect, 3.0, BG_RAISED);
            p.rect_stroke(rect, 3.0, stroke(1.0, LINE_SOFT), egui::StrokeKind::Inside);
            p.line_segment([pos2(rect.min.x + 1.0, rect.min.y + 6.0), pos2(rect.min.x + 1.0, rect.max.y - 6.0)], stroke(2.0, alpha(col, if muted { 0.25 } else { 0.9 })));
            text(&p, pos2(rect.min.x + 12.0, rect.min.y + 16.0), Align2::LEFT_CENTER, LAYER_NAME[i], body_medium(12.0), alpha(col, if muted { 0.4 } else { 1.0 }), 0.0);

            // Name: click to choose another file.
            let name = match layer {
                Some(l) => l.name.clone(),
                None => PathBuf::from(&patch.layers[i].path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            };
            let shown: String = if name.chars().count() > 14 { name.chars().take(13).chain("…".chars()).collect() } else { name };
            let name_rect = Rect::from_min_max(pos2(rect.min.x + 26.0, rect.min.y + 6.0), pos2(rect.max.x - 76.0, rect.min.y + 27.0));
            let resp = hit(ui, ("card-name", i), name_rect);
            let failed = layer.is_none() && status.errors[i].is_some();
            let name_col = if failed { BAD } else if resp.hovered() { Color32::WHITE } else { TEXT };
            text(&p, pos2(rect.min.x + 30.0, rect.min.y + 16.0), Align2::LEFT_CENTER, &shown, body(10.5), name_col, 0.2);
            if resp.hovered() {
                self.hint = "Click to choose another file. The arrows step through its folder, the cross empties the layer.";
            }
            if resp.clicked() {
                self.open_dialog(i);
            }
            // Step through the folder, or clear.
            let icon = |k: f32| Rect::from_center_size(pos2(rect.max.x - 14.0 - 16.0 * k, rect.min.y + 16.0), vec2(16.0, 18.0));
            let r_clear = hit(ui, ("card-clear", i), icon(0.0));
            let c = icon(0.0).center();
            let ic = if r_clear.hovered() { TEXT } else { TEXT_FAINT };
            p.line_segment([c + vec2(-3.5, -3.5), c + vec2(3.5, 3.5)], stroke(1.0, ic));
            p.line_segment([c + vec2(-3.5, 3.5), c + vec2(3.5, -3.5)], stroke(1.0, ic));
            if r_clear.clicked() {
                patch.layers[i] = LayerCfg::default();
                if i == 0 {
                    patch.first_light = false;
                }
            }
            // Audition: the sample as it is, without the synthesis or the effects.
            let auditioning = viz.preview.map(|pv| pv.0 == i).unwrap_or(false);
            if layer.is_some() {
                let r = icon(3.2);
                let resp = hit(ui, ("card-play", i), r);
                let c = r.center();
                let ic = if auditioning { col } else if resp.hovered() { TEXT } else { TEXT_DIM };
                if auditioning {
                    p.rect_filled(Rect::from_center_size(c, vec2(7.0, 7.0)), 1.0, ic);
                    p.circle_filled(c, 9.0, glow(col, 0.25));
                } else {
                    p.add(Shape::convex_polygon(vec![c + vec2(-3.0, -4.5), c + vec2(4.5, 0.0), c + vec2(-3.0, 4.5)], ic, stroke(0.0, ic)));
                }
                if resp.hovered() {
                    self.hint = "Play the sample itself, as recorded. Its position is shown on the chart; click the waveform to jump.";
                }
                if resp.clicked() {
                    if auditioning {
                        self.shared.engine.send(Command::PreviewStop);
                    } else {
                        let [from, to] = patch.layers[i].region;
                        self.shared.engine.send(Command::Preview { layer: i, from, to });
                    }
                }
            }
            if has_path {
                for (k, dir) in [(1.0, 1isize), (2.0, -1)] {
                    let resp = hit(ui, ("card-step", i, dir), icon(k));
                    let c = icon(k).center();
                    let ic = if resp.hovered() { TEXT } else { TEXT_FAINT };
                    let d = dir as f32 * 3.0;
                    p.add(Shape::line(vec![c + vec2(-d * 0.6, -4.0), c + vec2(d * 0.7, 0.0), c + vec2(-d * 0.6, 4.0)], stroke(1.0, ic)));
                    if resp.clicked() {
                        if let Some(next) = neighbour_file(&patch.layers[i].path, dir) {
                            load_into(patch, i, &next);
                        }
                    }
                }
            }

            // Waveform with the moments currently sounding.
            let wr = Rect::from_min_max(pos2(rect.min.x + 12.0, rect.min.y + 32.0), pos2(rect.max.x - 10.0, rect.max.y - 34.0));
            let mid = wr.center().y;
            p.line_segment([pos2(wr.min.x, mid), pos2(wr.max.x, mid)], stroke(1.0, LINE_SOFT));
            match layer {
                Some(layer) => {
                    let peak = layer.wave.iter().fold(1e-4f32, |m, w| m.max(w.1).max(-w.0));
                    let n = wr.width() as usize;
                    let wave_col = alpha(col, if muted { 0.2 } else { 0.62 });
                    for x in 0..n {
                        let a = x * layer.wave.len() / n;
                        let b = ((x + 1) * layer.wave.len() / n).max(a + 1).min(layer.wave.len());
                        let (lo, hi) = layer.wave[a..b].iter().fold((0f32, 0f32), |m, w| (m.0.min(w.0), m.1.max(w.1)));
                        let px = wr.min.x + x as f32 + 0.5;
                        let h = wr.height() * 0.5 - 1.0;
                        p.line_segment([pos2(px, mid - hi / peak * h - 0.5), pos2(px, mid - lo / peak * h + 0.5)], stroke(1.0, wave_col));
                    }
                    // The section in use: what lies outside is veiled.
                    let region = patch.layers[i].region;
                    let (x0, x1) = (wr.min.x + region[0] * wr.width(), wr.min.x + region[1] * wr.width());
                    let veil = alpha(BG_RAISED, 0.74);
                    if region[0] > 0.0 {
                        p.rect_filled(Rect::from_min_max(pos2(wr.min.x, wr.min.y), pos2(x0, wr.max.y)), 0.0, veil);
                    }
                    if region[1] < 1.0 {
                        p.rect_filled(Rect::from_min_max(pos2(x1, wr.min.y), pos2(wr.max.x, wr.max.y)), 0.0, veil);
                    }
                    let grab = wr.expand2(vec2(4.0, 0.0));
                    let pointer_x = ui.input(|inp| inp.pointer.latest_pos()).filter(|pp| grab.contains(*pp)).map(|pp| pp.x);
                    let near_edge = pointer_x.and_then(|x| {
                        let (d0, d1) = ((x - x0).abs(), (x - x1).abs());
                        if d0.min(d1) > 6.0 {
                            None
                        } else if d0 <= d1 {
                            Some(0)
                        } else {
                            Some(1)
                        }
                    });
                    for (w, x) in [(0usize, x0), (1, x1)] {
                        let hot = self.edge == Some((i, w)) || (self.edge.is_none() && self.scrub.is_none() && near_edge == Some(w));
                        let moved = if w == 0 { region[0] > 0.0 } else { region[1] < 1.0 };
                        let ec = if hot { Color32::WHITE } else if moved { alpha(TEXT, 0.8) } else { alpha(TEXT_DIM, 0.45) };
                        p.line_segment([pos2(x, wr.min.y), pos2(x, wr.max.y)], stroke(1.0, ec));
                        let d = if w == 0 { 5.0 } else { -5.0 };
                        p.add(Shape::convex_polygon(vec![pos2(x, wr.min.y), pos2(x + d, wr.min.y), pos2(x, wr.min.y + 6.0)], ec, stroke(0.0, ec)));
                        p.add(Shape::convex_polygon(vec![pos2(x, wr.max.y), pos2(x + d, wr.max.y), pos2(x, wr.max.y - 6.0)], ec, stroke(0.0, ec)));
                    }
                    if let Some((_, t)) = viz.preview.filter(|pv| pv.0 == i) {
                        let x = wr.min.x + (t / layer.duration.max(1e-3)).clamp(0.0, 1.0) * wr.width();
                        p.line_segment([pos2(x, wr.min.y), pos2(x, wr.max.y)], stroke(1.6, Color32::WHITE));
                    }
                    if viz.base_id == atlas.base_id {
                        for v in viz.voices.iter().filter(|v| v.active) {
                            let wmax = v.w[..v.n as usize].iter().fold(1e-6f32, |m, w| m.max(*w));
                            for j in 0..v.n as usize {
                                let pt = v.pts[j];
                                if (pt as usize) < atlas.len() && atlas.layer_of[pt as usize] as usize == i {
                                    let (_, f) = atlas.frame_of(pt);
                                    let x = wr.min.x + layer.time[f] / layer.duration.max(1e-3) * wr.width();
                                    let a = (v.w[j] / wmax) * v.level.clamp(0.0, 1.0).sqrt();
                                    p.line_segment([pos2(x, wr.min.y), pos2(x, wr.max.y)], stroke(1.0, alpha(Color32::WHITE, 0.15 + 0.7 * a)));
                                }
                            }
                        }
                    }
                    // Dragging over the waveform walks the cursor through the sample in time.
                    let resp = ui.interact(wr, Id::new(("card-wave", i)), Sense::click_and_drag());
                    let (pressed, down, pointer) = ui.input(|inp| (inp.pointer.primary_pressed(), inp.pointer.primary_down(), inp.pointer.latest_pos()));
                    let at = |x: f32| -> [f32; 2] {
                        let t = ((x - wr.min.x) / wr.width()).clamp(0.0, 1.0) * layer.duration;
                        let f = layer.time.partition_point(|&ft| ft < t).min(layer.n_frames - 1);
                        MapView::frame_pos(atlas, atlas.point(i, f))
                    };
                    let frac_of = |x: f32| ((x - wr.min.x) / wr.width()).clamp(0.0, 1.0);
                    if let Some((_, w)) = self.edge.filter(|e| e.0 == i && down) {
                        if let Some(pp) = pointer {
                            let f = frac_of(pp.x);
                            let r = &mut patch.layers[i].region;
                            if w == 0 {
                                r[0] = f.min(r[1] - 0.02).max(0.0);
                            } else {
                                r[1] = f.max(r[0] + 0.02).min(1.0);
                            }
                        }
                    }
                    if let (Some(w), true) = (near_edge, resp.double_clicked()) {
                        patch.layers[i].region[w] = w as f32;
                    }
                    if let Some(pp) = pointer.filter(|pp| grab.contains(*pp) && (resp.contains_pointer() || near_edge.is_some())) {
                        self.hint = "Drag to walk the cursor through this sample in time. Drag an edge to limit the part that is played; double-click it to reset.";
                        if pressed && self.scrub.is_none() && self.edge.is_none() {
                            if let Some(w) = near_edge {
                                self.edge = Some((i, w));
                            } else if auditioning {
                                // While the sample plays, a click moves the audition there.
                                let f = frac_of(pp.x);
                                let to = if f < region[1] { region[1] } else { 1.0 };
                                self.shared.engine.send(Command::Preview { layer: i, from: f, to });
                                self.edge = Some((usize::MAX, 0));
                            }
                        }
                        self.hint_lead = format!(
                            "{}, {:.1} s, {}, {} slices.  ",
                            layer.name,
                            layer.duration,
                            if layer.stereo { "stereo" } else { "mono" },
                            layer.n_frames
                        );
                        p.line_segment([pos2(pp.x, wr.min.y), pos2(pp.x, wr.max.y)], stroke(1.0, alpha(TEXT, 0.25)));
                        if pressed && self.scrub.is_none() && self.edge.is_none() {
                            self.scrub = Some(i);
                            let m = at(pp.x);
                            setter.begin_set_parameter(&self.params.cursor_x);
                            setter.begin_set_parameter(&self.params.cursor_y);
                            setter.set_parameter(&self.params.cursor_x, m[0]);
                            setter.set_parameter(&self.params.cursor_y, m[1]);
                            if patch.click_to_play {
                                self.shared.engine.send(Command::NoteOn { note: 60, vel: 0.8, pos: m });
                            }
                        }
                    }
                    if self.scrub == Some(i) && down {
                        if let Some(pp) = pointer {
                            let m = at(pp.x);
                            setter.set_parameter(&self.params.cursor_x, m[0]);
                            setter.set_parameter(&self.params.cursor_y, m[1]);
                        }
                    }
                }
                None => {
                    let msg = if status.busy { "listening" } else if failed { "could not be read" } else { "" };
                    caps(&p, wr.center(), Align2::CENTER_CENTER, msg, 9.0, if failed { BAD } else { TEXT_DIM });
                }
            }

            // Root note, level, mute.
            let by = rect.max.y - 17.0;
            let root = effective_root(patch, atlas, i);
            let auto = patch.layers[i].root.is_none();
            let root_rect = Rect::from_min_max(pos2(rect.min.x + 8.0, by - 9.0), pos2(rect.min.x + 84.0, by + 9.0));
            let id = Id::new(("root", i));
            let resp = ui.interact(root_rect, id, Sense::click_and_drag());
            if resp.drag_started() {
                ui.data_mut(|d| d.insert_temp(id, root));
            }
            if resp.dragged() {
                let fine = ui.input(|inp| inp.modifiers.shift);
                let v = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(root) - resp.drag_delta().y * if fine { 0.01 } else { 0.12 };
                let v = v.clamp(0.0, 127.0);
                ui.data_mut(|d| d.insert_temp(id, v));
                patch.layers[i].root = Some(if fine { (v * 100.0).round() / 100.0 } else { v.round() });
            }
            if resp.double_clicked() {
                patch.layers[i].root = None;
            }
            let hot = resp.hovered() || resp.dragged();
            if hot {
                self.hint = "Root note: the key on which the sample sounds at its own pitch (a dot marks a detected one). Drag to change, Shift for cents, double-click to detect.";
            }
            // The root note: the key on which the sample plays back at its own pitch.
            let (name, cents) = note_parts(root);
            let rr = text(&p, pos2(rect.min.x + 12.0, by), Align2::LEFT_CENTER, &name, body(10.5), if hot { Color32::WHITE } else { TEXT }, 0.2);
            let mut x = rr.max.x + 5.0;
            if cents != 0 {
                x = text(&p, pos2(x, by + 0.5), Align2::LEFT_CENTER, &format!("{cents:+}"), body(8.5), TEXT_DIM, 0.0).max.x + 5.0;
            }
            if auto && layer.map(|l| l.detected_root.is_some()).unwrap_or(false) {
                // A dot marks a root that was detected rather than set by hand.
                p.circle_filled(pos2(x + 2.0, by), 2.2, alpha(col, 0.9));
            }
            let (clicked, tr) = toggle(ui, ("mute", i), pos2(rect.max.x - 10.0, by), "mute", muted, BAD);
            if clicked {
                patch.layers[i].mute = !muted;
            }
            if ui.rect_contains_pointer(tr) {
                self.hint = "Mute this layer: its slices stay on the chart but are passed over.";
            }
            // Level: a short fader.
            let param = self.params.level(i);
            let track = Rect::from_min_max(pos2(tr.min.x - 46.0, by - 8.0), pos2(tr.min.x - 10.0, by + 8.0));
            let id = Id::new(("level", i));
            let resp = ui.interact(track, id, Sense::click_and_drag());
            if resp.drag_started() {
                setter.begin_set_parameter(param);
            }
            if resp.dragged() {
                if let Some(pp) = resp.interact_pointer_pos() {
                    setter.set_parameter_normalized(param, ((pp.x - track.min.x) / track.width()).clamp(0.0, 1.0));
                }
            }
            if resp.drag_stopped() {
                setter.end_set_parameter(param);
            }
            if resp.double_clicked() {
                set(setter, param, 0.8);
            }
            let v = param.unmodulated_normalized_value();
            let hot = resp.hovered() || resp.dragged();
            if hot {
                self.hint = "Layer level.";
            }
            p.line_segment([pos2(track.min.x, by), pos2(track.max.x, by)], stroke(1.0, LINE));
            p.line_segment([pos2(track.min.x, by), pos2(track.min.x + track.width() * v, by)], stroke(1.5, alpha(col, if muted { 0.3 } else { 0.9 })));
            p.circle_filled(pos2(track.min.x + track.width() * v, by), 3.0, if hot { Color32::WHITE } else { TEXT });
        }
    }

    fn open_dialog(&self, slot: usize) {
        // One dialog at a time.
        if self.dialog_open.swap(true, Ordering::AcqRel) {
            return;
        }
        let tx = self.dialog_tx.clone();
        let dir = self.last_dir.clone();
        let open = self.dialog_open.clone();
        let flag = open.clone();
        let spawned = std::thread::Builder::new().name("chaldene-dialog".into()).spawn(move || {
            let mut d = rfd::FileDialog::new().set_title("Load a sample").add_filter("Audio", &AUDIO_EXTENSIONS);
            if let Some(dir) = dir {
                d = d.set_directory(dir);
            }
            if let Some(path) = d.pick_file() {
                let _ = tx.send((slot, path));
            }
            open.store(false, Ordering::Release);
        });
        if spawned.is_err() {
            flag.store(false, Ordering::Release);
        }
    }

    // ---------------------------------------------------------------- controls

    fn panel(&mut self, ui: &mut Ui, setter: &ParamSetter, mode: Mode, accent: Color32) {
        let pr = &self.params.clone();
        let cw = (PANEL_X1 - PANEL_X0) / COLS;
        let top = |s: usize| MAP.min.y + s as f32 * SECTION_H;
        let head = |s: usize| top(s) + 6.0;
        let knobs = |s: usize| top(s) + 22.0;
        macro_rules! k {
            ($s:expr, $col:expr, $param:expr, $label:expr, $hint:expr) => {
                if knob(ui, setter, $param, pos2(col_x($col as f32), knobs($s)), cw, $label, accent, false).hovered() {
                    self.hint = $hint;
                }
            };
            ($s:expr, $col:expr, $param:expr, $label:expr, $hint:expr, bi) => {
                if knob(ui, setter, $param, pos2(col_x($col as f32), knobs($s)), cw, $label, accent, true).hovered() {
                    self.hint = $hint;
                }
            };
        }

        // motion
        let mcols = COLS;
        let mw = (PANEL_X1 - PANEL_X0) / mcols;
        macro_rules! km {
            ($col:expr, $param:expr, $label:expr, $hint:expr $(, $bi:ident)?) => {
                if knob(ui, setter, $param, pos2(PANEL_X0 + mw * ($col as f32 + 0.5), knobs(0)), mw, $label, accent, false $(|| stringify!($bi) == "bi")?).hovered() {
                    self.hint = $hint;
                }
            };
        }
        let mut line_to = PANEL_X1;
        match mode {
            Mode::Static | Mode::Orbit => {
                let (clicked, r) = toggle(ui, "hold", pos2(PANEL_X1, head(0)), "hold", pr.hold.value(), accent);
                if clicked {
                    set(setter, &pr.hold, !pr.hold.value());
                }
                if ui.rect_contains_pointer(r) {
                    self.hint = "Hold: each note stays where the cursor was when it started, so chords can span the chart.";
                }
                line_to = r.min.x - 10.0;
                if mode == Mode::Orbit {
                    // The orbit's shape is a small picture of itself rather than a knob.
                    let c = pos2(r.min.x - 26.0, head(0));
                    let resp = orbit_shape(ui, setter, &pr.orbit_shape, c, accent);
                    if resp.hovered() || resp.dragged() {
                        self.hint = "Shape of the orbit: drag up or down, from a circle to a leaning, slowly turning ellipse. Double-click for a circle.";
                    }
                    line_to = c.x - 24.0;
                }
            }
            Mode::Path => {
                let dirs = [PathDir::Forward, PathDir::Bounce, PathDir::Loop];
                let cur = dirs.iter().position(|d| *d == pr.path_dir.value()).unwrap_or(0);
                let (clicked, r) = selector(ui, "dir", pos2(PANEL_X1, head(0)), &["forward", "bounce", "loop"], cur, accent);
                if let Some(i) = clicked {
                    set(setter, &pr.path_dir, dirs[i]);
                }
                if ui.rect_contains_pointer(r) {
                    self.hint = "Forward: start to end, then from the start again. Bounce: there and back. Loop: around the closed path.";
                }
                let (clicked, r) = toggle(ui, "sync", pos2(r.min.x - 14.0, head(0)), "sync", pr.path_sync.value(), accent);
                if clicked {
                    set(setter, &pr.path_sync, !pr.path_sync.value());
                }
                if ui.rect_contains_pointer(r) {
                    self.hint = "Sync: time the path in beats and bars of the host tempo instead of in Hz.";
                }
                line_to = r.min.x - 10.0;
            }
            Mode::Drift => {}
        }
        heading(ui, pos2(PANEL_X0, head(0)), "motion", line_to);
        km!(0, &pr.spread, "spread", "Spread: how many neighbouring slices are blended in. 0 is one exact slice, more is smoother.");
        km!(1, &pr.wander, "wander", "Wander: a small random walk around the position.");
        km!(2, &pr.fuse, "fuse", "Fuse: adds to every slice its closest-sounding counterpart from each other layer.");
        match mode {
            Mode::Static => {}
            Mode::Orbit => {
                km!(3, &pr.orbit_radius, "radius", "Radius of the orbit around the cursor.");
                km!(4, &pr.orbit_rate, "rate", "Orbit rate: revolutions per second.");
                km!(5, &pr.start, "start", "Start: where on the orbit a note begins. The dot on the orbit shows it.");
            }
            Mode::Path => {
                if pr.path_sync.value() {
                    km!(3, &pr.path_div, "length", "Length: how long one trip along the path takes, in beats or bars.");
                } else {
                    km!(3, &pr.path_speed, "speed", "Speed: trips along the path per second.");
                }
                km!(4, &pr.path_curve, "curve", "Curve: from straight legs to rounded corners.");
                km!(5, &pr.start, "start", "Start: where along the path a note begins. The ring on the path shows it.");
            }
            Mode::Drift => {
                km!(3, &pr.drift_force, "force", "Force: how strictly the voice follows the sample's timeline. 100 % is plain playback, 0 % freezes.");
                km!(4, &pr.drift_rate, "rate", "Rate: playback speed and direction along the timeline.", bi);
            }
        }

        // tune
        let q = [Quality::Crisp, Quality::Lofi];
        let cur = q.iter().position(|x| *x == pr.quality.value()).unwrap_or(0);
        let (clicked, r) = selector(ui, "quality", pos2(PANEL_X1, head(1)), &["crisp", "lofi"], cur, accent);
        if let Some(i) = clicked {
            set(setter, &pr.quality, q[i]);
        }
        if ui.rect_contains_pointer(r) {
            self.hint = "Crisp: clean repitching. Lofi: the sound of an early sampler, with aliasing that follows the pitch.";
        }
        heading(ui, pos2(PANEL_X0, head(1)), "tune", r.min.x - 10.0);
        k!(1, 0, &pr.octave, "octave", "Octave transposition.", bi);
        k!(1, 1, &pr.semi, "semi", "Semitone transposition.", bi);
        k!(1, 2, &pr.fine, "fine", "Fine tuning in cents.", bi);
        k!(1, 3, &pr.bend_range, "bend", "Pitch bend range in semitones.");
        k!(1, 4, &pr.slide_amount, "slide", "Slide: how strongly MPE slide (note brightness) moves its target.");
        // What MPE slide (note brightness) is routed to: click to step through.
        let targets = [SlideTarget::Off, SlideTarget::Tilt, SlideTarget::Texture, SlideTarget::Stretch, SlideTarget::Bloom];
        let names = ["off", "tilt", "texture", "stretch", "bloom"];
        let cur = targets.iter().position(|t| *t == pr.slide_target.value()).unwrap_or(0);
        let c = pos2(col_x(5.0), knobs(1) + KNOB_R + 4.0);
        let rect = Rect::from_center_size(c + vec2(0.0, 8.0), vec2(cw, 50.0));
        let resp = hit(ui, "slide-target", rect);
        let p = ui.painter();
        caps(p, c - vec2(0.0, 6.0), Align2::CENTER_CENTER, "slide to", 7.5, TEXT_FAINT);
        caps(p, c + vec2(0.0, 8.0), Align2::CENTER_CENTER, names[cur], 9.0, if resp.hovered() { Color32::WHITE } else if cur == 0 { TEXT_DIM } else { accent });
        p.line_segment([c + vec2(-14.0, 18.0), c + vec2(14.0, 18.0)], stroke(1.0, LINE));
        if resp.hovered() {
            self.hint = "What MPE slide (note brightness) moves. Click for the next target, right-click for the previous.";
        }
        if resp.clicked() {
            set(setter, &pr.slide_target, targets[(cur + 1) % targets.len()]);
        }
        if resp.secondary_clicked() {
            set(setter, &pr.slide_target, targets[(cur + targets.len() - 1) % targets.len()]);
        }

        // envelope
        heading(ui, pos2(PANEL_X0, head(2)), "envelope", PANEL_X1);
        k!(2, 0, &pr.attack, "attack", "Attack time.");
        k!(2, 1, &pr.decay, "decay", "Decay time.");
        k!(2, 2, &pr.sustain, "sustain", "Sustain level.");
        k!(2, 3, &pr.release, "release", "Release time.");
        {
            let area = Rect::from_min_max(pos2(col_x(4.0) - cw * 0.5 + 8.0, knobs(2) + 4.0), pos2(PANEL_X1, knobs(2) + 52.0));
            let p = ui.painter();
            let (a, d, s, r) = (pr.attack.unmodulated_normalized_value(), pr.decay.unmodulated_normalized_value(), pr.sustain.value(), pr.release.unmodulated_normalized_value());
            let seg = area.width() / 3.6;
            let x1 = area.min.x + (0.08 + 0.92 * a) * seg;
            let x2 = x1 + (0.08 + 0.92 * d) * seg;
            let x3 = x2 + 0.6 * seg;
            let x4 = x3 + (0.08 + 0.92 * r) * seg;
            let y = |v: f32| area.max.y - v * area.height();
            let mut pts = vec![pos2(area.min.x, y(0.0)), pos2(x1, y(1.0))];
            for i in 1..=10 {
                let t = i as f32 / 10.0;
                pts.push(pos2(x1 + (x2 - x1) * t, y(s + (1.0 - s) * (-4.0 * t).exp() * (1.0 - t))));
            }
            pts.push(pos2(x3, y(s)));
            for i in 1..=10 {
                let t = i as f32 / 10.0;
                pts.push(pos2(x3 + (x4 - x3) * t, y(s * (-4.0 * t).exp() * (1.0 - t))));
            }
            p.line_segment([pos2(area.min.x, y(0.0)), pos2(area.max.x, y(0.0))], stroke(1.0, LINE_SOFT));
            p.add(Shape::line(pts, stroke(1.3, alpha(accent, 0.85))));
        }

        // spectrum
        heading(ui, pos2(PANEL_X0, head(3)), "spectrum", PANEL_X1);
        k!(3, 0, &pr.texture, "texture", "Texture: 0 % partials only, 50 % as recorded, 100 % only the noise between them.");
        k!(3, 1, &pr.tilt, "tilt", "Tilt: darker to the left, brighter to the right.", bi);
        k!(3, 2, &pr.flutter, "flutter", "Flutter: every partial wavers at its own pace, which also widens the stereo image.");
        k!(3, 3, &pr.stretch, "stretch", "Stretch: moves partials apart (bell-like) or together around the root note.", bi);
        k!(3, 4, &pr.bloom, "bloom", "Bloom: towards a full, saw-like profile on the right, towards few and odd partials on the left.", bi);
        k!(3, 5, &pr.width, "width", "Width: stereo width of the sample itself.");

        // saturate | filter
        heading(ui, pos2(PANEL_X0, head(4)), "saturate", col_x(3.0) - cw * 0.5 - 8.0);
        let ft = [FilterType::Low, FilterType::Band, FilterType::High];
        let cur = ft.iter().position(|x| *x == pr.filter_type.value()).unwrap_or(0);
        let (clicked, r) = selector(ui, "filter", pos2(PANEL_X1, head(4)), &["low", "band", "high"], cur, accent);
        if let Some(i) = clicked {
            set(setter, &pr.filter_type, ft[i]);
        }
        if ui.rect_contains_pointer(r) {
            self.hint = "Filter type: low pass, band pass or high pass.";
        }
        heading(ui, pos2(col_x(3.0) - cw * 0.5 + 6.0, head(4)), "filter", r.min.x - 10.0);
        k!(4, 0, &pr.sat_mix, "mix", "Saturation amount.");
        k!(4, 1, &pr.sat_drive, "drive", "Saturation drive.");
        k!(4, 2, &pr.sat_colour, "colour", "Saturation colour: from neutral to warm and dark.");
        k!(4, 3.5, &pr.filter_freq, "freq", "Filter frequency.");
        k!(4, 4.5, &pr.filter_res, "res", "Filter resonance.");

        // reverb
        heading(ui, pos2(PANEL_X0, head(5)), "reverb", PANEL_X1);
        k!(5, 0, &pr.verb_mix, "mix", "Reverb amount.");
        k!(5, 1, &pr.verb_size, "size", "Reverb size.");
        k!(5, 2, &pr.verb_decay, "decay", "Reverb decay. Above 90 % the tail feeds itself and keeps building.");
        k!(5, 3, &pr.verb_tone, "tone", "Reverb tone: darker or brighter tail.");
        k!(5, 4, &pr.verb_mod, "mod", "Reverb modulation: movement inside the tail.");

        // output
        heading(ui, pos2(PANEL_X0, head(6)), "output", PANEL_X1);
        k!(6, 0, &pr.even, "even", "Even: levels out loud and quiet slices, so quiet corners of the chart become playable.");
        k!(6, 1, &pr.glue, "glue", "Glue: compresses the output, lifting quiet passages and taming loud ones.");
        k!(6, 2, &pr.gain, "gain", "Output gain.");
        {
            let area = Rect::from_min_max(pos2(col_x(3.0) - cw * 0.5 + 10.0, knobs(6) + 12.0), pos2(PANEL_X1, knobs(6) + 40.0));
            let p = ui.painter();
            let peaks = [f32::from_bits(self.shared.engine.peak_l.load(Ordering::Relaxed)), f32::from_bits(self.shared.engine.peak_r.load(Ordering::Relaxed))];
            let norm = |db: f32| ((db + 54.0) / 60.0).clamp(0.0, 1.0);
            for (c, peak) in peaks.iter().enumerate() {
                let y = area.min.y + 4.0 + c as f32 * 9.0;
                let db = 20.0 * peak.max(1e-6).log10();
                p.line_segment([pos2(area.min.x, y), pos2(area.max.x, y)], stroke(3.0, LINE_SOFT));
                let x = area.min.x + area.width() * norm(db);
                if x > area.min.x + 0.5 {
                    p.line_segment([pos2(area.min.x, y), pos2(x, y)], stroke(3.0, if db > -1.0 { BAD } else { alpha(accent, 0.9) }));
                }
            }
            for db in [-48.0f32, -24.0, -12.0, 0.0] {
                let x = area.min.x + area.width() * norm(db);
                p.line_segment([pos2(x, area.min.y + 18.0), pos2(x, area.min.y + 21.0)], stroke(1.0, TEXT_FAINT));
                text(p, pos2(x, area.min.y + 29.0), Align2::CENTER_CENTER, &format!("{db:.0}"), body(8.0), TEXT_FAINT, 0.0);
            }
        }
    }
}

fn mode_glyph(p: &egui::Painter, c: Pos2, mode: Mode, col: Color32) {
    match mode {
        Mode::Static => {
            p.circle_stroke(c, 6.0, stroke(1.0, col));
            p.circle_filled(c, 1.8, col);
        }
        Mode::Orbit => {
            let pts: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.0 * std::f32::consts::TAU;
                    let (x, y) = (7.5 * t.cos(), 3.6 * t.sin());
                    pos2(c.x + x * 0.9 - y * 0.45, c.y + x * 0.45 + y * 0.9)
                })
                .collect();
            p.add(Shape::line(pts, stroke(1.0, col)));
            p.circle_filled(c + vec2(5.4, 4.6), 1.9, col);
        }
        Mode::Path => {
            let pts = vec![c + vec2(-7.0, 4.0), c + vec2(-2.0, -4.5), c + vec2(3.0, 3.0), c + vec2(7.5, -3.0)];
            p.add(Shape::line(pts.clone(), stroke(1.0, col)));
            for q in pts {
                p.circle_filled(q, 1.6, col);
            }
        }
        Mode::Drift => {
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let t = i as f32 / 20.0;
                    pos2(c.x - 8.0 + 16.0 * t, c.y + 4.0 * (t * std::f32::consts::TAU * 1.25).sin() * (0.4 + 0.6 * t))
                })
                .collect();
            p.add(Shape::line(pts, stroke(1.0, col)));
        }
    }
}

fn card_rect(i: usize) -> Rect {
    let gap = 10.0;
    let w = (MAP.width() - gap * (NUM_LAYERS as f32 - 1.0)) / NUM_LAYERS as f32;
    Rect::from_min_max(pos2(MAP.min.x + (w + gap) * i as f32, CARDS_TOP), pos2(MAP.min.x + (w + gap) * i as f32 + w, CARDS_BOTTOM))
}

/// A layer that holds nothing (the built-in sound counts as something).
fn is_free(patch: &Patch, i: usize) -> bool {
    patch.layers[i].path.is_empty() && !(i == 0 && patch.first_light)
}

/// The layer a file dropped at this position goes into: the card under it, else the first
/// free layer.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn drop_slot(at: Pos2, patch: &Patch) -> Option<usize> {
    (0..NUM_LAYERS).find(|&i| card_rect(i).expand(5.0).contains(at)).or_else(|| (0..NUM_LAYERS).find(|&i| is_free(patch, i)))
}

fn load_into(patch: &mut Patch, slot: usize, path: &std::path::Path) {
    patch.layers[slot] = LayerCfg { path: path.to_string_lossy().to_string(), ..Default::default() };
    if slot == 0 {
        patch.first_light = false;
    }
}

/// The next or previous audio file in the same folder, wrapping around.
fn neighbour_file(path: &str, dir: isize) -> Option<PathBuf> {
    let path = PathBuf::from(path);
    let mut files: Vec<PathBuf> = std::fs::read_dir(path.parent()?).ok()?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_file() && is_audio_file(p)).collect();
    files.sort();
    let i = files.iter().position(|p| *p == path)?;
    let n = files.len() as isize;
    Some(files[(i as isize + dir).rem_euclid(n) as usize].clone())
}
