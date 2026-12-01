//! The sample map: a zoomable scatter of the whole library, the similarity bar and the
//! Search & Filter panel.

use std::collections::HashSet;

use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, Mesh, PointerButton, Pos2, Rect, Sense, Shape, StrokeKind};

use super::widgets::*;
use super::{Gui, MARGIN};
use crate::library::SampleMeta;
use crate::model::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Param {
    MainFreq,
    Length,
    Brightness,
    Noisiness,
    Drumminess,
    Attack,
}

impl Param {
    pub const ALL: [Param; 6] =
        [Param::MainFreq, Param::Length, Param::Brightness, Param::Noisiness, Param::Drumminess, Param::Attack];
    pub fn label(self) -> &'static str {
        match self {
            Param::MainFreq => "Main Freq",
            Param::Length => "Length",
            Param::Brightness => "Brightness",
            Param::Noisiness => "Noisiness",
            Param::Drumminess => "Drumminess",
            Param::Attack => "Attack",
        }
    }
    pub fn norm(self, s: &SampleMeta) -> f32 {
        let log = |v: f32, lo: f32, hi: f32| ((v.max(lo) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0);
        match self {
            Param::MainFreq => log(s.main_freq, 20.0, 20000.0),
            Param::Length => log(s.length, 0.01, 10.0),
            Param::Brightness => log(s.brightness, 60.0, 16000.0),
            Param::Noisiness => s.noisiness.sqrt().clamp(0.0, 1.0),
            Param::Drumminess => s.drumminess.clamp(0.0, 1.0),
            Param::Attack => log(s.attack + 0.001, 0.001, 0.5),
        }
    }
    fn next(self) -> Param {
        let i = Param::ALL.iter().position(|p| *p == self).unwrap_or(0);
        Param::ALL[(i + 1) % Param::ALL.len()]
    }
}

pub(crate) struct View {
    pub center: [f32; 2],
    pub zoom: f32,
    pub axes: bool,
    pub ax: Param,
    pub ay: Param,
}

impl Default for View {
    fn default() -> Self {
        Self { center: [0.5, 0.5], zoom: 1.0, axes: false, ax: Param::Brightness, ay: Param::Length }
    }
}

impl View {
    pub fn focus_on(&mut self, p: [f32; 2]) {
        if self.zoom > 1.2 {
            self.center = p;
        }
    }
    /// Pixels per normalised unit, horizontally and vertically. The map is stretched to use
    /// the available space; distances on it are relative anyway.
    fn scale(&self, rect: Rect) -> (f32, f32) {
        ((rect.width() - 70.0).max(100.0) * self.zoom, (rect.height() - 90.0).max(100.0) * self.zoom)
    }
    fn origin(&self, rect: Rect) -> Pos2 {
        pos2(rect.center().x, rect.center().y - 8.0)
    }
    fn to_screen(&self, rect: Rect, p: [f32; 2]) -> Pos2 {
        let (sx, sy) = self.scale(rect);
        let o = self.origin(rect);
        pos2(o.x + (p[0] - self.center[0]) * sx, o.y + (p[1] - self.center[1]) * sy)
    }
    fn to_norm(&self, rect: Rect, p: Pos2) -> [f32; 2] {
        let (sx, sy) = self.scale(rect);
        let o = self.origin(rect);
        [self.center[0] + (p.x - o.x) / sx, self.center[1] + (p.y - o.y) / sy]
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct Filter {
    pub text: String,
    pub cats: [bool; 9],
    pub favorites: bool,
    pub freq: [f32; 2],
    pub length: [f32; 2],
    pub drum: [f32; 2],
    pub roots_off: HashSet<u16>,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            text: String::new(),
            cats: [false; 9],
            favorites: false,
            freq: [0.0, 1.0],
            length: [0.0, 1.0],
            drum: [0.0, 1.0],
            roots_off: HashSet::new(),
        }
    }
}

impl Filter {
    pub fn is_default(&self) -> bool {
        *self == Filter::default()
    }
}

/// The tessellated map for one view, reused for as long as nothing moves.
pub(crate) struct MapCache {
    key: [u32; 7],
    rev: u64,
    ghosts: std::sync::Arc<Mesh>,
    points: std::sync::Arc<Mesh>,
}

const GRID_N: usize = 72;

/// A small white sprite whose opacity falls off from the centre as `f` says (0 = centre,
/// 1 = edge). The points and the glow of the glass are drawn with these, so they have no hard edge.
fn sprite(ctx: &egui::Context, name: &str, n: usize, f: impl Fn(f32) -> f32) -> egui::TextureHandle {
    let mut px = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = ((x as f32 + 0.5) / n as f32 - 0.5, (y as f32 + 0.5) / n as f32 - 0.5);
            let a = (f((dx * dx + dy * dy).sqrt() * 2.0).clamp(0.0, 1.0) * 255.0) as u8;
            px.extend_from_slice(&[a, a, a, a]);
        }
    }
    ctx.load_texture(name, egui::ColorImage::from_rgba_premultiplied([n, n], &px), egui::TextureOptions::LINEAR)
}

const UV: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

#[derive(Default)]
pub(crate) struct Grid {
    cells: Vec<Vec<u32>>,
}

impl Grid {
    fn build(points: &[[f32; 2]], visible: &[u32]) -> Self {
        let mut cells = vec![Vec::new(); GRID_N * GRID_N];
        for &i in visible {
            let p = points[i as usize];
            let cx = ((p[0] * GRID_N as f32) as usize).min(GRID_N - 1);
            let cy = ((p[1] * GRID_N as f32) as usize).min(GRID_N - 1);
            cells[cy * GRID_N + cx].push(i);
        }
        Self { cells }
    }

    /// The visible point closest to `p` within `radius` (normalised units).
    pub fn nearest(&self, points: &[[f32; 2]], p: [f32; 2], radius: f32) -> Option<u32> {
        if self.cells.is_empty() {
            return None;
        }
        let r = radius.min(0.5);
        let c = |v: f32| ((v * GRID_N as f32).floor() as i64).clamp(0, GRID_N as i64 - 1) as usize;
        let (x0, x1, y0, y1) = (c(p[0] - r), c(p[0] + r), c(p[1] - r), c(p[1] + r));
        let mut best: Option<(f32, u32)> = None;
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                for &i in &self.cells[cy * GRID_N + cx] {
                    let q = points[i as usize];
                    let d = (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2);
                    if d <= r * r && best.map(|b| d < b.0).unwrap_or(true) {
                        best = Some((d, i));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }
}

impl Gui {
    /// Recomputes where every sample sits on the map for the current layout mode.
    pub(crate) fn rebuild_points(&mut self) {
        let v = &self.view;
        self.points = if v.axes {
            self.lib
                .samples
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    // A touch of deterministic jitter keeps identical values from stacking up.
                    let h = crate::engine::seq::hash3(i as u32, 17, 3);
                    let jx = ((h & 0xFFFF) as f32 / 65535.0 - 0.5) * 0.012;
                    let jy = (((h >> 16) & 0xFFFF) as f32 / 65535.0 - 0.5) * 0.012;
                    [
                        (0.04 + 0.92 * v.ax.norm(s) + jx).clamp(0.0, 1.0),
                        (0.96 - 0.92 * v.ay.norm(s) + jy).clamp(0.0, 1.0),
                    ]
                })
                .collect()
        } else {
            // Stretch the similarity layout so it fills the unit square in both directions.
            let mut lo = [f32::MAX; 2];
            let mut hi = [f32::MIN; 2];
            for s in &self.lib.samples {
                for a in 0..2 {
                    lo[a] = lo[a].min(s.pos[a]);
                    hi[a] = hi[a].max(s.pos[a]);
                }
            }
            self.lib
                .samples
                .iter()
                .map(|s| {
                    let f = |a: usize| 0.02 + 0.96 * (s.pos[a] - lo[a]) / (hi[a] - lo[a]).max(1e-6);
                    [f(0), f(1)]
                })
                .collect()
        };
        self.grid = Grid::build(&self.points, &self.visible);
        self.points_rev += 1;
    }

    /// Applies the Search & Filter settings.
    pub(crate) fn refilter(&mut self) {
        let f = &self.filter;
        let terms: Vec<String> = f.text.to_lowercase().split_whitespace().map(|s| s.to_string()).collect();
        let any_cat = f.cats.iter().any(|c| *c);
        let n = self.lib.len();
        let mut mask = vec![false; n];
        for (i, s) in self.lib.samples.iter().enumerate() {
            if any_cat && !f.cats[s.category.index()] {
                continue;
            }
            if f.roots_off.contains(&s.root) {
                continue;
            }
            if f.favorites && !self.favorites.contains(&s.path) {
                continue;
            }
            let in_range = |v: f32, r: [f32; 2]| (r[0] <= 0.001 || v >= r[0]) && (r[1] >= 0.999 || v <= r[1]);
            if !in_range(Param::MainFreq.norm(s), f.freq)
                || !in_range(Param::Length.norm(s), f.length)
                || !in_range(Param::Drumminess.norm(s), f.drum)
            {
                continue;
            }
            if !terms.is_empty() && !terms.iter().all(|t| self.lower_paths[i].contains(t.as_str())) {
                continue;
            }
            mask[i] = true;
        }
        self.visible = (0..n as u32).filter(|&i| mask[i as usize]).collect();
        self.mask = mask;
        self.points_rev += 1;
        self.cat_counts = [0; 9];
        for &i in &self.visible {
            self.cat_counts[self.lib.samples[i as usize].category.index()] += 1;
        }
        if self.points.len() != n {
            self.rebuild_points();
        } else {
            self.grid = Grid::build(&self.points, &self.visible);
        }
        // Similarity lists were computed for the old filter.
        self.slot_sims = Default::default();
        if let Some(sel) = self.selected.filter(|s| (*s as usize) < n) {
            self.sim = self.make_sim(sel);
        }
        if self.playground.is_some() {
            self.playground_rebuild_samples();
        }
    }

    /// The Browse page: the chart on its screen, the similarity strip under it and the
    /// arrange / find / types panel beside it.
    pub(crate) fn browse_view(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let side_w = 196.0;
        let bezel = Rect::from_min_max(
            pos2(rect.left() + MARGIN, rect.top() + 10.0),
            pos2(rect.right() - MARGIN - side_w - 14.0, rect.bottom() - 56.0),
        );
        // A moulded bezel around a tube: the frame is sunk into the plate, the glass into the frame.
        let frame = Color32::from_rgb(38, 36, 33);
        let screen = bezel.shrink(10.0);
        well(ui.painter(), bezel, 16.0, frame);
        ui.painter().rect_filled(screen, 12.0, SCREEN);
        self.map_view(ui, screen);
        {
            let p = ui.painter();
            // The chart is clipped to a rectangle; the frame covers what spills past the corners.
            p.rect_stroke(screen, 12.0, stroke(8.0, frame), StrokeKind::Outside);
            p.rect_stroke(screen.expand(1.0), 13.0, stroke(2.0, Color32::BLACK), StrokeKind::Outside);
            p.rect_stroke(bezel.shrink(1.5), 15.0, stroke(1.0, alpha(Color32::WHITE, 0.07)), StrokeKind::Inside);
        }
        self.sim_bar(ui, Rect::from_min_max(pos2(bezel.left(), bezel.bottom() + 9.0), pos2(bezel.right(), rect.bottom() - 9.0)));
        self.browse_side(ui, Rect::from_min_max(pos2(bezel.right() + 14.0, rect.top() + 10.0), pos2(rect.right() - MARGIN, rect.bottom() - 8.0)));
    }

    pub(crate) fn map_view(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let painter = ui.painter_at(rect);
        let resp = ui.interact(rect, ui.id().with("map"), Sense::click_and_drag());
        help(
            ui,
            &resp,
            "Click or drag across the chart to audition samples. Right-drag pans, the wheel zooms, double-click loads into a matching pad.",
        );

        if self.lib.is_empty() {
            let scanning = crate::library::global().is_scanning();
            painter.text(
                rect.center() - vec2(0.0, 14.0),
                Align2::CENTER_CENTER,
                if scanning { "Listening to your samples…" } else { "Your sample map is empty" },
                font(20.0),
                TEXT,
            );
            painter.text(
                rect.center() + vec2(0.0, 14.0),
                Align2::CENTER_CENTER,
                if scanning {
                    "The map appears when the analysis is finished. Progress is shown at the bottom right."
                } else {
                    "Add a folder of drum samples to get started."
                },
                font(12.5),
                TEXT_DIM,
            );
            if !scanning {
                let b = Rect::from_center_size(rect.center() + vec2(0.0, 52.0), vec2(150.0, 28.0));
                if button(ui, b, "empty-add", "Add sample folder…", false, ACCENT).clicked() {
                    self.folders_open = true;
                }
            }
            return;
        }

        let (dot_tex, haze_tex) = {
            let s = self.sprites.get_or_insert_with(|| {
                (
                    sprite(ui.ctx(), "taygete-dot", 16, |d| (1.0 - d) / 0.4),
                    sprite(ui.ctx(), "taygete-haze", 32, |d| (1.0 - d).max(0.0).powi(2)),
                )
            });
            (s.0.id(), s.1.id())
        };

        // --- Navigation ---
        let hover = resp.hover_pos();
        if let Some(hp) = hover {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let before = self.view.to_norm(rect, hp);
                self.view.zoom = (self.view.zoom * (scroll * 0.004).exp()).clamp(0.6, 60.0);
                let after = self.view.to_norm(rect, hp);
                self.view.center[0] += before[0] - after[0];
                self.view.center[1] += before[1] - after[1];
            }
        }
        if resp.dragged_by(PointerButton::Secondary) || resp.dragged_by(PointerButton::Middle) {
            let (sx, sy) = self.view.scale(rect);
            let d = resp.drag_delta();
            self.view.center[0] -= d.x / sx;
            self.view.center[1] -= d.y / sy;
        }
        self.view.center[0] = self.view.center[0].clamp(-0.2, 1.2);
        self.view.center[1] = self.view.center[1].clamp(-0.2, 1.2);

        // --- Picking ---
        let (sx, sy) = self.view.scale(rect);
        let pick_radius = 18.0 / sx.min(sy);
        let hovered = hover.and_then(|hp| self.grid.nearest(&self.points, self.view.to_norm(rect, hp), pick_radius));
        // A press auditions exactly once: it selects the sample under the pointer, or replays
        // it if it is already selected. Dragging on auditions each new sample it passes over.
        let (primary_down, primary_pressed) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_pressed()));
        if resp.is_pointer_button_down_on() && primary_down {
            if let Some(i) = hovered {
                if self.selected != Some(i) {
                    self.select(i, true, true);
                } else if primary_pressed {
                    if self.hot_swap.is_some() {
                        self.select(i, false, false);
                    } else {
                        self.shared.preview(&self.lib.samples[i as usize].path);
                    }
                }
            }
        }
        if resp.double_clicked() && self.hot_swap.is_none() {
            if let Some(i) = self.selected.filter(|s| hovered == Some(*s)) {
                let cat = self.lib.samples[i as usize].category;
                let slot = (0..NUM_SLOTS)
                    .find(|&s| !self.p.slots[s].lock && self.p.slots[s].sample.as_ref().map(|x| x.category) == Some(cat))
                    .or_else(|| (0..NUM_SLOTS).find(|&s| SLOT_ROLES[s] == cat && !self.p.slots[s].lock));
                if let Some(slot) = slot {
                    self.load_into_slot(slot, i as usize);
                    self.set_status(format!("Loaded into slot {}", slot + 1));
                }
            }
        }

        // --- Graticule: an atlas grid that pans and zooms with the chart, lettered along the
        // top and numbered down the side so a place on it has a name ("C4") ---
        {
            let tl = self.view.to_norm(rect, rect.min);
            let br = self.view.to_norm(rect, rect.max);
            let step = 0.125;
            let (i0, i1) = ((tl[0] / step).floor() as i32, (br[0] / step).ceil() as i32);
            let (j0, j1) = ((tl[1] / step).floor() as i32, (br[1] / step).ceil() as i32);
            let line = |i: i32| alpha(AMBER, if i.rem_euclid(4) == 0 { 0.10 } else { 0.045 });

            // The glass is a little lighter in the middle.
            let mut lift = Mesh::with_texture(haze_tex);
            lift.add_rect_with_uv(
                Rect::from_center_size(rect.center(), vec2(rect.width() * 1.25, rect.height() * 1.5)),
                UV,
                alpha(Color32::from_rgb(120, 104, 72), 0.16),
            );
            painter.add(Shape::mesh(lift));

            // A scatter of faint background stars, fixed to the chart.
            for k in 0..320u32 {
                let h = crate::engine::seq::hash3(k, 71, 9);
                let q = [((h & 0xFFFF) as f32 / 65535.0) * 1.6 - 0.3, (((h >> 16) & 0xFFFF) as f32 / 65535.0) * 1.6 - 0.3];
                let sp = self.view.to_screen(rect, q);
                if rect.contains(sp) {
                    let b = (k % 7) as f32 / 6.0;
                    painter.circle_filled(sp, 0.6 + 0.6 * b, alpha(Color32::from_rgb(255, 236, 200), 0.07 + 0.10 * b));
                }
            }

            // Fine dots subdivide each square once there is room for them.
            let sub = step / 4.0;
            let (sx, _) = self.view.scale(rect);
            if sub * sx >= 18.0 {
                let mut dots = Mesh::default();
                let col = alpha(AMBER, 0.13);
                for i in (i0 * 4)..=(i1 * 4) {
                    for j in (j0 * 4)..=(j1 * 4) {
                        if i % 4 != 0 && j % 4 != 0 {
                            let c = self.view.to_screen(rect, [i as f32 * sub, j as f32 * sub]);
                            dots.add_colored_rect(Rect::from_center_size(c.round(), vec2(1.0, 1.0)), col);
                        }
                    }
                }
                painter.add(Shape::mesh(dots));
            }

            // Ruler ticks along the top and left edges of the glass.
            let tick = step / 8.0;
            for i in (i0 * 8)..=(i1 * 8) {
                let x = self.view.to_screen(rect, [i as f32 * tick, 0.0]).x.round() + 0.5;
                let len = if i % 8 == 0 { 0.0 } else if i % 4 == 0 { 5.0 } else { 3.0 };
                painter.line_segment([pos2(x, rect.top()), pos2(x, rect.top() + len)], stroke(1.0, alpha(AMBER, 0.32)));
            }
            for j in (j0 * 8)..=(j1 * 8) {
                let y = self.view.to_screen(rect, [0.0, j as f32 * tick]).y.round() + 0.5;
                let len = if j % 8 == 0 { 0.0 } else if j % 4 == 0 { 5.0 } else { 3.0 };
                painter.line_segment([pos2(rect.left(), y), pos2(rect.left() + len, y)], stroke(1.0, alpha(AMBER, 0.32)));
            }
            for i in i0..=i1 {
                let x = self.view.to_screen(rect, [i as f32 * step, 0.0]).x;
                painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], stroke(1.0, line(i)));
                if (0..8).contains(&i) {
                    let mid = self.view.to_screen(rect, [(i as f32 + 0.5) * step, 0.0]).x;
                    painter.text(pos2(mid, rect.top() + 11.0), Align2::CENTER_CENTER, (b'A' + i as u8) as char, mono(8.0), alpha(AMBER, 0.42));
                }
            }
            for j in j0..=j1 {
                // Kept off the rows the scan lines darken, or some lines would come out fainter.
                let mut y = self.view.to_screen(rect, [0.0, j as f32 * step]).y.round();
                if (y - rect.top() - 1.0).rem_euclid(3.0) < 0.5 {
                    y += 1.0;
                }
                painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], stroke(1.0, line(j)));
                if (0..8).contains(&j) {
                    let mid = self.view.to_screen(rect, [0.0, (j as f32 + 0.5) * step]).y;
                    painter.text(pos2(rect.left() + 12.0, mid), Align2::CENTER_CENTER, (j + 1).to_string(), mono(8.0), alpha(AMBER, 0.42));
                }
            }
            // Register marks where the lines cross.
            for i in i0..=i1 {
                for j in j0..=j1 {
                    let c = self.view.to_screen(rect, [i as f32 * step, j as f32 * step]);
                    let col = alpha(AMBER, 0.24);
                    painter.line_segment([c - vec2(3.0, 0.0), c + vec2(3.0, 0.0)], stroke(1.0, col));
                    painter.line_segment([c - vec2(0.0, 3.0), c + vec2(0.0, 3.0)], stroke(1.0, col));
                }
            }
        }

        // --- Axes labels ---
        if self.view.axes {
            let a = self.view.to_screen(rect, [0.04, 0.96]);
            let bx = self.view.to_screen(rect, [0.96, 0.96]);
            let by = self.view.to_screen(rect, [0.04, 0.04]);
            painter.line_segment([a, bx], stroke(1.2, alpha(AMBER, 0.55)));
            painter.line_segment([a, by], stroke(1.2, alpha(AMBER, 0.55)));
            painter.text(bx + vec2(0.0, 12.0), Align2::RIGHT_CENTER, format!("{} >", self.view.ax.label().to_uppercase()), mono(8.5), alpha(AMBER, 0.8));
            painter.text(by + vec2(8.0, 0.0), Align2::LEFT_TOP, format!("^ {}", self.view.ay.label().to_uppercase()), mono(8.5), alpha(AMBER, 0.8));
        }

        // --- Points ---
        // Tessellating tens of thousands of points every frame is wasteful, so the meshes are
        // kept until the view, the layout or the filter changes.
        let size = (1.7 + 0.9 * self.view.zoom.log2().max(0.0)).min(7.0);
        let key = [rect.left(), rect.top(), rect.right(), rect.bottom(), self.view.center[0], self.view.center[1], self.view.zoom]
            .map(f32::to_bits);
        let fresh = matches!(&self.map_cache, Some(c) if c.key == key && c.rev == self.points_rev);
        if !fresh {
            let bounds = rect.expand(6.0);
            let mut ghosts = Mesh::default();
            if !self.filter.is_default() {
                let ghost = alpha(Color32::from_rgb(150, 140, 120), 0.10);
                for (i, p) in self.points.iter().enumerate() {
                    if self.mask.get(i).copied().unwrap_or(false) {
                        continue;
                    }
                    let sp = self.view.to_screen(rect, *p);
                    if bounds.contains(sp) {
                        ghosts.add_colored_rect(Rect::from_center_size(sp, vec2(1.5, 1.5)), ghost);
                    }
                }
            }
            let mut points = Mesh::with_texture(dot_tex);
            let d = (size * 1.8).max(2.7);
            for &i in &self.visible {
                let sp = self.view.to_screen(rect, self.points[i as usize]);
                if !bounds.contains(sp) {
                    continue;
                }
                let col = cat_color(self.lib.samples[i as usize].category);
                points.add_rect_with_uv(Rect::from_center_size(sp, vec2(d, d)), UV, col);
            }
            self.map_cache = Some(MapCache {
                key,
                rev: self.points_rev,
                ghosts: std::sync::Arc::new(ghosts),
                points: std::sync::Arc::new(points),
            });
        }
        if let Some(cache) = &self.map_cache {
            if !cache.ghosts.is_empty() {
                painter.add(Shape::Mesh(cache.ghosts.clone()));
            }
            if !cache.points.is_empty() {
                painter.add(Shape::Mesh(cache.points.clone()));
            }
        }

        // --- Similarity constellation, slots, selection ---
        if let Some(&anchor) = self.sim.items.first() {
            let a = self.view.to_screen(rect, self.points[anchor as usize]);
            for &j in self.sim.items.iter().skip(1) {
                let b = self.view.to_screen(rect, self.points[j as usize]);
                // Kept faint: at full zoom-out the neighbours sit almost on top of each other.
                let cream = Color32::from_rgb(255, 236, 200);
                painter.line_segment([a, b], stroke(1.0, alpha(cream, 0.07)));
                painter.circle_stroke(b, size * 0.5 + 2.0, stroke(1.0, alpha(cream, if self.view.zoom < 2.0 { 0.16 } else { 0.4 })));
            }
        }
        for slot in 0..NUM_SLOTS {
            if let Some(i) = self.slot_lib_index(slot) {
                let sp = self.view.to_screen(rect, self.points[i as usize]);
                let col = self.slot_color(slot);
                painter.circle_filled(sp, 8.5, alpha(SCREEN, 0.92));
                painter.circle_stroke(sp, 8.5, stroke(1.8, col));
                painter.text(sp + vec2(0.0, -0.5), Align2::CENTER_CENTER, (slot + 1).to_string(), mono(8.5), TEXT);
            }
        }
        // The selected sample sits in a reticle.
        if let Some(i) = self.selected {
            let sp = self.view.to_screen(rect, self.points[i as usize]);
            let t = ui.input(|i| i.time) as f32;
            let r = 11.0 + 1.2 * (t * 3.0).sin();
            let col = Color32::from_rgb(255, 236, 200);
            painter.circle_stroke(sp, r, stroke(1.4, col));
            for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
                painter.line_segment([sp + d * (r + 3.0), sp + d * (r + 10.0)], stroke(1.4, col));
            }
            painter.circle_filled(sp, 4.0, cat_color(self.lib.samples[i as usize].category));
        }

        // The tube itself: scan lines, darkening towards the edge, a sheen on the glass.
        {
            let mut y = rect.top() + 1.0;
            while y < rect.bottom() {
                painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], stroke(1.0, alpha(Color32::BLACK, 0.08)));
                y += 3.0;
            }
            for k in 0..7 {
                painter.rect_stroke(rect, 12.0, stroke(10.0 + k as f32 * 14.0, alpha(Color32::BLACK, 0.07)), StrokeKind::Inside);
            }
            let mut sheen = Mesh::default();
            let top = alpha(Color32::WHITE, 0.035);
            let none = Color32::TRANSPARENT;
            let h = rect.height() * 0.45;
            sheen.colored_vertex(rect.left_top(), top);
            sheen.colored_vertex(rect.right_top(), top);
            sheen.colored_vertex(rect.right_top() + vec2(0.0, h), none);
            sheen.colored_vertex(rect.left_top() + vec2(0.0, h), none);
            sheen.add_triangle(0, 1, 2);
            sheen.add_triangle(0, 2, 3);
            painter.add(Shape::mesh(sheen));
        }

        // Readouts in the corners.
        for (x0, x1) in [(rect.left() + 8.0, rect.left() + 210.0), (rect.right() - 170.0, rect.right() - 8.0)] {
            let mut fade = Mesh::default();
            let dark = alpha(SCREEN, 0.85);
            let (y0, y1) = (rect.bottom() - 26.0, rect.bottom() - 4.0);
            let (inner, outer) = if x0 < rect.center().x { (x0, x1) } else { (x1, x0) };
            fade.colored_vertex(pos2(inner, y0), dark);
            fade.colored_vertex(pos2(outer, y0), Color32::TRANSPARENT);
            fade.colored_vertex(pos2(outer, y1), Color32::TRANSPARENT);
            fade.colored_vertex(pos2(inner, y1), dark);
            fade.add_triangle(0, 1, 2);
            fade.add_triangle(0, 2, 3);
            painter.add(Shape::mesh(fade));
        }
        painter.text(
            rect.left_bottom() + vec2(16.0, -14.0),
            Align2::LEFT_CENTER,
            if self.view.axes {
                format!("X {}  Y {}", self.view.ax.label(), self.view.ay.label()).to_uppercase()
            } else {
                "SIMILARITY".to_string()
            },
            mono(8.0),
            alpha(AMBER, 0.6),
        );
        painter.text(
            rect.right_bottom() + vec2(-16.0, -14.0),
            Align2::RIGHT_CENTER,
            format!("{} SHOWN  ×{:.1}", self.visible.len(), self.view.zoom),
            mono(8.0),
            alpha(AMBER, 0.6),
        );
        if let (Some(i), Some(hp)) = (hovered, hover) {
            let s = &self.lib.samples[i as usize];
            let sp = self.view.to_screen(rect, self.points[i as usize]);
            painter.circle_stroke(sp, 6.0, stroke(1.0, alpha(Color32::WHITE, 0.7)));
            let label = format!("{}  ·  {}  ·  {:.0} ms  ·  {:.0} Hz", s.name, s.category.label(), s.length * 1000.0, s.main_freq);
            let galley = painter.layout_no_wrap(label, mono(9.0), AMBER);
            let mut tl = hp + vec2(16.0, -28.0);
            tl.x = tl.x.min(rect.right() - galley.size().x - 24.0);
            tl.y = tl.y.max(rect.top() + 6.0);
            let bg = Rect::from_min_size(tl, galley.size() + vec2(14.0, 9.0));
            painter.rect_filled(bg, 3.0, alpha(Color32::from_rgb(20, 16, 11), 0.94));
            painter.rect_stroke(bg, 3.0, stroke(1.0, alpha(AMBER, 0.45)), StrokeKind::Inside);
            painter.galley(tl + vec2(7.0, 4.5), galley, AMBER);
        }

        // Name of the selected sample, along the bottom edge of the screen.
        if let Some(i) = self.selected {
            let s = &self.lib.samples[i as usize];
            let label = format!("{}  ·  {}  ·  {:.0} ms  ·  {:.0} Hz", s.name, s.category.label(), s.length * 1000.0, s.main_freq);
            let galley = painter.layout_no_wrap(label, mono(9.5), AMBER);
            let r = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 20.0), galley.size() + vec2(20.0, 10.0));
            painter.rect_filled(r, 3.0, alpha(Color32::from_rgb(20, 16, 11), 0.94));
            painter.rect_stroke(r, 3.0, stroke(1.0, alpha(AMBER, 0.45)), StrokeKind::Inside);
            painter.galley(r.min + vec2(10.0, 5.0), galley, AMBER);
        }

        // Hot swap banner.
        if let Some(slot) = self.hot_swap.as_ref().map(|h| h.slot) {
            let r = Rect::from_center_size(pos2(rect.center().x, rect.top() + 30.0), vec2(620.0, 36.0));
            let col = self.slot_color(slot);
            ui.painter().rect_filled(r, 6.0, alpha(WELL_HI, 0.96));
            ui.painter().rect_stroke(r, 6.0, stroke(1.2, col), StrokeKind::Inside);
            ui.painter().text(
                pos2(r.left() + 16.0, r.center().y),
                Align2::LEFT_CENTER,
                format!("Hot swap · pad {} — every sample you pick is loaded right away", slot + 1),
                font(10.5),
                TEXT,
            );
            let b = Rect::from_min_size(pos2(r.right() - 146.0, r.top() + 6.0), vec2(70.0, 22.0));
            if button(ui, b, "hs-cancel", "Cancel", false, BAD).clicked() {
                self.cancel_hot_swap();
            }
            let b = Rect::from_min_size(pos2(r.right() - 70.0, r.top() + 6.0), vec2(60.0, 22.0));
            if button(ui, b, "hs-ok", "Keep", true, GOOD).clicked() {
                self.hot_swap = None;
            }
        }
    }

    /// The panel beside the screen: how the chart is arranged, search, and sample types.
    fn browse_side(&mut self, ui: &mut egui::Ui, r: Rect) {
        let x = r.left();
        let w = r.width();
        let section = |ui: &egui::Ui, y: f32, s: &str| {
            let p = ui.painter();
            let t = p.text(pos2(x, y), Align2::LEFT_CENTER, s, font(8.5), INK_DIM);
            p.line_segment([pos2(t.right() + 6.0, y), pos2(x + w, y)], stroke(1.0, alpha(INK_DIM, 0.35)));
        };

        let mut y = r.top() + 8.0;
        section(ui, y, "ARRANGE BY");
        y += 12.0;
        let resp = button(ui, Rect::from_min_size(pos2(x, y), vec2(108.0, 24.0)), "mode-sim", "Similarity", !self.view.axes, ACCENT);
        if resp.clicked() && self.view.axes {
            self.view.axes = false;
            self.rebuild_points();
        }
        help(ui, &resp, "Arrange samples by overall similarity: neighbours sound alike.");
        let resp = button(ui, Rect::from_min_size(pos2(x + 112.0, y), vec2(w - 112.0, 24.0)), "mode-axes", "Axes", self.view.axes, ACCENT);
        if resp.clicked() && !self.view.axes {
            self.view.axes = true;
            self.rebuild_points();
        }
        help(ui, &resp, "Arrange samples along two measurable properties of your choice.");
        y += 30.0;
        if self.view.axes {
            let resp = button(ui, Rect::from_min_size(pos2(x, y), vec2(w, 24.0)), "axis-x", &format!("X   {}", self.view.ax.label()), false, ACCENT);
            if resp.clicked() {
                self.view.ax = self.view.ax.next();
                self.rebuild_points();
            }
            help(ui, &resp, "Click to change the property on the horizontal axis.");
            let resp = button(ui, Rect::from_min_size(pos2(x, y + 28.0), vec2(w, 24.0)), "axis-y", &format!("Y   {}", self.view.ay.label()), false, ACCENT);
            if resp.clicked() {
                self.view.ay = self.view.ay.next();
                self.rebuild_points();
            }
            help(ui, &resp, "Click to change the property on the vertical axis.");
        } else {
            for (i, l) in ["X   —", "Y   —"].iter().enumerate() {
                let b = Rect::from_min_size(pos2(x, y + i as f32 * 28.0), vec2(w, 24.0));
                ui.painter().rect_stroke(b, 4.0, stroke(1.0, alpha(INK_DIM, 0.35)), StrokeKind::Inside);
                ui.painter().text(b.center(), Align2::CENTER_CENTER, *l, font(10.0), alpha(INK_DIM, 0.5));
            }
        }
        y += 56.0;
        let resp = button(ui, Rect::from_min_size(pos2(x, y), vec2(w, 24.0)), "view-fit", "Fit chart to screen", false, ACCENT);
        if resp.clicked() {
            self.view.zoom = 1.0;
            self.view.center = [0.5, 0.5];
        }
        help(ui, &resp, "Reset zoom and position so the whole chart is visible.");
        y += 44.0;

        section(ui, y, "FIND");
        y += 12.0;
        let mut text = self.filter.text.clone();
        let resp = ui.put(
            Rect::from_min_size(pos2(x, y + 1.0), vec2(w, 24.0)),
            egui::TextEdit::singleline(&mut text)
                .hint_text("Search names and folders…")
                .font(font(10.5))
                .margin(egui::Margin::symmetric(7, 0))
                .vertical_align(egui::Align::Center),
        );
        if text != self.filter.text {
            self.filter.text = text;
            self.refilter();
        }
        help(ui, &resp, "Type to keep only samples whose file or folder name matches every word.");
        y += 32.0;
        let resp = button(ui, Rect::from_min_size(pos2(x, y), vec2(96.0, 24.0)), "filter", "Filters…", self.filter_open || !self.filter.is_default(), ACCENT);
        if resp.clicked() {
            self.filter_open = !self.filter_open;
        }
        help(ui, &resp, "Search & Filter: narrow the chart and every similarity list by name, type, pitch, length…");
        let fr = Rect::from_min_size(pos2(x + 100.0, y), vec2(w - 100.0, 24.0));
        let resp = button(ui, fr, "folders", "Folders…", self.folders_open, ACCENT);
        if crate::library::global().is_scanning() {
            led(ui.painter(), pos2(fr.right() - 10.0, fr.center().y), 2.6, WARN, 1.0);
        }
        if resp.clicked() {
            self.folders_open = !self.folders_open;
        }
        help(ui, &resp, "Sample folders: add your own collections and rescan them.");
        y += 44.0;

        // Types: a column of keys, one per kind of sound.
        section(ui, y, "TYPES");
        y += 12.0;
        let any = self.filter.cats.iter().any(|c| *c);
        for cat in Category::ALL {
            let kr = Rect::from_min_size(pos2(x, y), vec2(w, 26.0));
            let resp = ui.interact(kr, ui.id().with(("legend", cat.index())), Sense::click());
            let on = self.filter.cats[cat.index()];
            let col = cat_color(cat);
            let p = ui.painter();
            let face = cap(p, kr, 4.0, if resp.hovered() { mix(KEY, Color32::WHITE, 0.10) } else { KEY }, on || resp.is_pointer_button_down_on());
            led(p, pos2(face.left() + 14.0, face.center().y), 3.6, col, if on { 1.0 } else if any { 0.0 } else { 0.7 });
            p.text(pos2(face.left() + 28.0, face.center().y), Align2::LEFT_CENTER, cat.label(), font(10.0), if any && !on { TEXT_DIM } else { TEXT });
            p.text(
                pos2(face.right() - 10.0, face.center().y),
                Align2::RIGHT_CENTER,
                self.cat_counts[cat.index()].to_string(),
                mono(8.0),
                TEXT_DIM,
            );
            if resp.clicked() {
                let additive = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                if !additive {
                    let was_only = on && self.filter.cats.iter().filter(|c| **c).count() == 1;
                    self.filter.cats = [false; 9];
                    self.filter.cats[cat.index()] = !was_only;
                } else {
                    self.filter.cats[cat.index()] = !on;
                }
                self.refilter();
            }
            help(ui, &resp, "Show only this type of sound. Shift-click to combine several types.");
            y += 30.0;
        }
        legend(ui.painter(), pos2(x + 2.0, y + 6.0), Align2::LEFT_CENTER, "SHIFT-CLICK TO COMBINE");
    }

    /// The similarity strip under the screen.
    fn sim_bar(&mut self, ui: &mut egui::Ui, bar: Rect) {
        let cy = bar.center().y;
        let mut x = bar.left() + 2.0;
        legend(ui.painter(), pos2(x, cy), Align2::LEFT_CENTER, "SIMILAR");
        x += 54.0;
        let shift = ui.input(|i| i.modifiers.shift);
        let step = if shift { 5 } else { 1 };
        let r = icon_button(ui, Rect::from_min_size(pos2(x, cy - 12.0), vec2(24.0, 24.0)), "sim-first", Icon::First, false, ACCENT);
        if r.clicked() && !self.sim.items.is_empty() {
            self.sim.pos = 1.min(self.sim.items.len() - 1);
            self.step_sim(-1);
        }
        help(ui, &r, "Back to the sample this similarity list was built from.");
        x += 24.0;
        let r = icon_button(ui, Rect::from_min_size(pos2(x, cy - 12.0), vec2(24.0, 24.0)), "sim-prev", Icon::Left, false, ACCENT);
        if r.clicked() {
            self.step_sim(-step);
        }
        help(ui, &r, "Previous similar sample (Left arrow; hold Shift to jump 5).");
        x += 24.0;
        let r = icon_button(ui, Rect::from_min_size(pos2(x, cy - 12.0), vec2(24.0, 24.0)), "sim-next", Icon::Right, false, ACCENT);
        if r.clicked() {
            self.step_sim(step);
        }
        help(ui, &r, "Next similar sample (Right arrow; hold Shift to jump 5).");
        x += 34.0;

        // The list itself: a row of lights in a slot, nearest first.
        let right_controls = 212.0;
        let slot_r = Rect::from_min_max(pos2(x, cy - 14.0), pos2(bar.right() - right_controls, cy + 14.0));
        well(ui.painter(), slot_r, 14.0, WELL);
        let dots_x = slot_r.left() + 8.0;
        let dots_w = slot_r.width() - 16.0;
        let n = self.sim.items.len();
        let mut clicked: Option<usize> = None;
        for k in 0..=crate::gui::SIM_LEN {
            let dx = dots_x + dots_w * (k as f32 + 0.5) / (crate::gui::SIM_LEN + 1) as f32;
            let c = pos2(dx, cy);
            if k >= n {
                ui.painter().circle_filled(c, 1.5, WELL_HI);
                continue;
            }
            let idx = self.sim.items[k];
            let col = cat_color(self.lib.samples[idx as usize].category);
            let r = Rect::from_center_size(c, vec2(dots_w / (crate::gui::SIM_LEN + 1) as f32, 26.0));
            let resp = ui.interact(r, ui.id().with(("simdot", k)), Sense::click());
            let cur = k == self.sim.pos;
            let p = ui.painter();
            if cur {
                p.circle_stroke(c, 8.5, stroke(1.6, Color32::WHITE));
            }
            p.circle_filled(c, if cur || resp.hovered() { 5.0 } else { 3.6 }, col);
            if k == 0 {
                p.circle_stroke(c, 6.2, stroke(1.0, alpha(col, 0.7)));
            }
            if resp.clicked() {
                clicked = Some(k);
            }
            if resp.hovered() {
                help(ui, &resp, &format!("{} — click to audition", self.lib.samples[idx as usize].name));
            }
        }
        if let Some(k) = clicked {
            self.sim.pos = k;
            let idx = self.sim.items[k];
            self.select(idx, false, true);
        }

        let mut x = bar.right() - right_controls + 8.0;
        let r = icon_button(ui, Rect::from_min_size(pos2(x, cy - 13.0), vec2(26.0, 26.0)), "sim-refresh", Icon::Refresh, false, ACCENT);
        if r.clicked() {
            self.refresh_sim();
        }
        help(ui, &r, "Refresh: build a new similarity list around the current sample, using the current filters (Ctrl+Left).");
        x += 38.0;
        legend(ui.painter(), pos2(x, cy), Align2::LEFT_CENTER, "HISTORY");
        x += 56.0;
        let r = icon_button(ui, Rect::from_min_size(pos2(x, cy - 14.0), vec2(22.0, 14.0)), "hist-up", Icon::Up, false, ACCENT);
        if r.clicked() {
            self.history_step(-1);
        }
        help(ui, &r, "Back through the samples you have listened to (Up arrow).");
        let r = icon_button(ui, Rect::from_min_size(pos2(x, cy), vec2(22.0, 14.0)), "hist-down", Icon::Down, false, ACCENT);
        if r.clicked() {
            self.history_step(1);
        }
        help(ui, &r, "Forward through the samples you have listened to (Down arrow).");
        x += 34.0;
        let fav = self.selected.map(|i| self.favorites.contains(&self.lib.samples[i as usize].path)).unwrap_or(false);
        let r = icon_button(ui, Rect::from_min_size(pos2(x, cy - 13.0), vec2(26.0, 26.0)), "fav", Icon::Heart, fav, BAD);
        if r.clicked() {
            if let Some(i) = self.selected {
                self.toggle_favorite(i);
            }
        }
        help(ui, &r, "Mark the selected sample as a favorite. Favorites can be filtered in Search & Filter.");
        x += 32.0;
        let r = icon_button(ui, Rect::from_min_size(pos2(x, cy - 13.0), vec2(26.0, 26.0)), "reveal", Icon::Folder, false, ACCENT);
        if r.clicked() {
            if let Some(i) = self.selected {
                let path = std::path::Path::new(&self.lib.samples[i as usize].path);
                if let Some(dir) = path.parent() {
                    jupiter_common::desktop::reveal(dir);
                }
            }
        }
        help(ui, &r, "Open the folder that contains the selected sample in your file manager.");
    }

    /// Floating Search & Filter panel.
    pub(crate) fn filter_window(&mut self, ctx: &egui::Context) {
        if !self.filter_open {
            return;
        }
        let before = self.filter.clone();
        let mut open = true;
        egui::Window::new("Search & Filter")
            .open(&mut open)
            .default_pos(pos2(super::WIDTH as f32 - 500.0, super::HEAD_H + 16.0))
            .resizable(false)
            .collapsible(false)
            .default_width(250.0)
            .show(ctx, |ui| {
                ui.set_width(250.0);
                ui.add(egui::TextEdit::singleline(&mut self.filter.text).hint_text("Search…").desired_width(f32::INFINITY));
                ui.add_space(4.0);
                for row in Category::ALL.chunks(3) {
                    ui.horizontal(|ui| {
                        for cat in row {
                            let (r, _) = ui.allocate_exact_size(vec2(78.0, 24.0), Sense::hover());
                            let on = self.filter.cats[cat.index()];
                            if button(ui, r, ("fcat", cat.index()), cat.label(), on, cat_color(*cat)).clicked() {
                                self.filter.cats[cat.index()] = !on;
                            }
                        }
                    });
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(24.0, 22.0), Sense::hover());
                    if icon_button(ui, r, "ffav", Icon::Heart, self.filter.favorites, BAD).clicked() {
                        self.filter.favorites = !self.filter.favorites;
                    }
                    ui.label(egui::RichText::new("Favorites only").size(13.0).color(INK_DIM));
                });
                ui.separator();
                let hz = |v: f32| 20.0 * 1000f32.powf(v);
                let secs = |v: f32| 0.01 * 1000f32.powf(v);
                let f = &mut self.filter;
                let rows: [(&str, &mut [f32; 2], String); 3] = [
                    ("Main Freq", &mut f.freq, String::new()),
                    ("Length", &mut f.length, String::new()),
                    ("Drumminess", &mut f.drum, String::new()),
                ];
                for (k, (label, range, _)) in rows.into_iter().enumerate() {
                    let value = match k {
                        0 => format!("{:.0} – {:.0} Hz", hz(range[0]), hz(range[1])),
                        1 => format!("{:.0} – {:.0} ms", secs(range[0]) * 1000.0, secs(range[1]) * 1000.0),
                        _ => format!("{:.0} – {:.0} %", range[0] * 100.0, range[1] * 100.0),
                    };
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(label).size(13.0).color(INK_DIM));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(value).size(12.0).color(INK_DIM));
                        });
                    });
                    let (r, _) = ui.allocate_exact_size(vec2(250.0, 16.0), Sense::hover());
                    let (mut lo, mut hi) = (range[0], range[1]);
                    range_slider(ui, r, ("frange", k), &mut lo, &mut hi, ACCENT);
                    *range = [lo, hi];
                }
                ui.separator();
                ui.label(egui::RichText::new("Sample folders").size(13.0).color(INK_DIM));
                let roots = self.lib.roots.clone();
                for (i, root) in roots.iter().enumerate() {
                    let name = std::path::Path::new(root).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| root.clone());
                    let mut on = !self.filter.roots_off.contains(&(i as u16));
                    if ui.checkbox(&mut on, egui::RichText::new(name).size(13.0)).changed() {
                        if on {
                            self.filter.roots_off.remove(&(i as u16));
                        } else {
                            self.filter.roots_off.insert(i as u16);
                        }
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Reset").clicked() {
                        self.filter = Filter::default();
                    }
                    let pct = 100.0 * self.visible.len() as f32 / self.lib.len().max(1) as f32;
                    ui.label(
                        egui::RichText::new(format!("{} of {} ({:.0}%)", self.visible.len(), self.lib.len(), pct))
                            .size(12.5)
                            .color(INK_DIM),
                    );
                });
            });
        if !open {
            self.filter_open = false;
        }
        if self.filter != before {
            self.refilter();
        }
    }
}
