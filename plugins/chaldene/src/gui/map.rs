//! The chart: every frame of every loaded sample as a star, on a haze of where the sound is
//! dense, with the paths voices take drawn over it.

use std::f32::consts::TAU;

use nih_plug::prelude::ParamSetter;
use nih_plug_egui::egui::epaint::{Mesh, Vertex, WHITE_UV};
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, ColorImage, Id, PointerButton, Pos2, Rect, Sense, Shape, TextureHandle, TextureOptions, Ui};

use super::theme::*;
use super::widgets::fader;
use crate::analysis::embed::{Atlas, Ranges, ASPECT, NUM_LAYERS};
use crate::engine::{path_point, Command, Viz};
use crate::params::{ChaldeneParams, Mode, Patch, PathDir, MAX_NODES};
use crate::shared::{Shared, Status};

const NEB_W: usize = 300;
const NEB_H: usize = 200;
const SPRITE: usize = 48;
const MOUSE_NOTE: u8 = 60;

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Play,
    Pan,
    Node(usize),
}

#[derive(PartialEq, Clone)]
struct CacheKey {
    atlas: u64,
    rect: [i32; 4],
    zoom: u32,
    centre: [u32; 2],
    mute: [bool; NUM_LAYERS],
    ranges: Ranges,
    threads: bool,
}

struct Cache {
    key: CacheKey,
    stars: Mesh,
    threads: Mesh,
}

pub struct MapView {
    pub zoom: f32,
    pub centre: [f32; 2],
    sprite: Option<TextureHandle>,
    nebula: Option<(u64, [bool; NUM_LAYERS], Ranges, TextureHandle)>,
    cache: Option<Cache>,
    drag: Drag,
    pub hover: Option<u32>,
    /// Set while the pointer is over one of the chart's own controls.
    pub hint: Option<&'static str>,
}

impl MapView {
    /// Textures belong to one egui context, and every opened editor window gets a new one while
    /// this view lives on. Called for each new window so the textures are made again.
    pub fn forget_textures(&mut self) {
        self.sprite = None;
        self.nebula = None;
    }
}

pub struct MapArgs<'a> {
    pub atlas: &'a Atlas,
    pub viz: &'a Viz,
    pub params: &'a ChaldeneParams,
    pub setter: &'a ParamSetter<'a>,
    pub shared: &'a Shared,
    pub patch: &'a mut Patch,
    pub status: &'a Status,
    /// Per layer, the points inside its chosen section.
    pub ranges: Ranges,
    pub mode: Mode,
    pub accent: Color32,
    pub time: f64,
}

#[derive(Clone, Copy)]
struct View {
    rect: Rect,
    zoom: f32,
    centre: [f32; 2],
}

impl View {
    /// Map position (0..1 on both axes) to screen.
    fn to_screen(&self, u: f32, v: f32) -> Pos2 {
        pos2(
            self.rect.min.x + ((u - self.centre[0]) * self.zoom + 0.5) * self.rect.width(),
            self.rect.min.y + ((v - self.centre[1]) * self.zoom + 0.5) * self.rect.height(),
        )
    }
    fn from_screen(&self, p: Pos2) -> [f32; 2] {
        [
            ((p.x - self.rect.min.x) / self.rect.width() - 0.5) / self.zoom + self.centre[0],
            ((p.y - self.rect.min.y) / self.rect.height() - 0.5) / self.zoom + self.centre[1],
        ]
    }
}

fn hash(mut v: u32) -> u32 {
    v = v.wrapping_mul(0x9E3779B1) ^ 0x85EBCA6B;
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B3C6D);
    v ^ (v >> 12)
}

fn box_blur<const N: usize>(buf: &mut [[f32; N]], w: usize, h: usize, r: usize, passes: usize) {
    let mut tmp = vec![[0f32; N]; buf.len()];
    let norm = 1.0 / (2 * r + 1) as f32;
    for _ in 0..passes {
        for y in 0..h {
            let row = y * w;
            let mut acc = [0f32; N];
            for x in 0..=r.min(w - 1) {
                for c in 0..N {
                    acc[c] += buf[row + x][c];
                }
            }
            for x in 0..w {
                for c in 0..N {
                    tmp[row + x][c] = acc[c] * norm;
                }
                if x + r + 1 < w {
                    for c in 0..N {
                        acc[c] += buf[row + x + r + 1][c];
                    }
                }
                if x >= r {
                    for c in 0..N {
                        acc[c] -= buf[row + x - r][c];
                    }
                }
            }
        }
        for x in 0..w {
            let mut acc = [0f32; N];
            for y in 0..=r.min(h - 1) {
                for c in 0..N {
                    acc[c] += tmp[y * w + x][c];
                }
            }
            for y in 0..h {
                for c in 0..N {
                    buf[y * w + x][c] = acc[c] * norm;
                }
                if y + r + 1 < h {
                    for c in 0..N {
                        acc[c] += tmp[(y + r + 1) * w + x][c];
                    }
                }
                if y >= r {
                    for c in 0..N {
                        acc[c] -= tmp[(y - r) * w + x][c];
                    }
                }
            }
        }
    }
}

/// The background glow. It answers to how crowded a place is compared with the chart as a
/// whole: where slices gather it burns in their colour and falls off quickly, and where they
/// are no denser than average there is none. An evenly scattered chart is therefore dark, with
/// light only where loud slices cluster.
fn nebula_image(atlas: &Atlas, mute: &[bool; NUM_LAYERS], ranges: &Ranges) -> ColorImage {
    // Colour in the first three channels, weight in the fourth.
    let mut near = vec![[0f32; 4]; NEB_W * NEB_H];
    let mut total = 0f32;
    for i in 0..atlas.len() {
        let l = atlas.layer_of[i] as usize;
        let Some(layer) = atlas.layers[l].as_ref() else { continue };
        let out = (i as u32) < ranges[l].0 || (i as u32) >= ranges[l].1;
        let loud = layer.loud[i - atlas.start[l]];
        let w = (0.15 + 0.85 * loud * loud) * if mute[l] || out { 0.1 } else { 1.0 };
        let x = (atlas.x[i] / ASPECT * NEB_W as f32).clamp(0.0, NEB_W as f32 - 1.0) as usize;
        let y = (atlas.y[i] * NEB_H as f32).clamp(0.0, NEB_H as f32 - 1.0) as usize;
        let c = LAYER[l];
        let px = &mut near[y * NEB_W + x];
        px[0] += w * c.r() as f32 / 255.0;
        px[1] += w * c.g() as f32 / 255.0;
        px[2] += w * c.b() as f32 / 255.0;
        px[3] += w;
        total += w;
    }
    box_blur(&mut near, NEB_W, NEB_H, 3, 3);
    // What every pixel would hold if the same slices were spread evenly, and from that the
    // crowding in excess of it, in the colour of whatever is crowding.
    let even = (total / (NEB_W * NEB_H) as f32).max(1e-9);
    let mut core: Vec<[f32; 3]> = near
        .iter()
        .map(|p| {
            let excess = (p[3] / even - 1.4).max(0.0) / p[3].max(1e-9);
            [p[0] * excess, p[1] * excess, p[2] * excess]
        })
        .collect();
    // That light then spills outwards: each wider veil is the one before, spread further and
    // counted for less, which adds up to a bright rim that thins out over a long distance.
    let mut rim = core.clone();
    box_blur(&mut core, NEB_W, NEB_H, 1, 3);
    box_blur(&mut rim, NEB_W, NEB_H, 4, 3);
    let mut veil = rim.clone();
    box_blur(&mut veil, NEB_W, NEB_H, 12, 2);
    //let mut haze = veil.clone();
    //box_blur(&mut haze, NEB_W, NEB_H, 38, 2);
    let mut img = ColorImage::new([NEB_W, NEB_H], Color32::BLACK);
    for y in 0..NEB_H {
        for x in 0..NEB_W {
            let i = y * NEB_W + x;
            let (dx, dy) = (x as f32 / NEB_W as f32 - 0.5, y as f32 / NEB_H as f32 - 0.5);
            let vignette = 1.0 - 1.5 * (dx * dx + dy * dy);
            let base = [9.0 * vignette + 2.0, 11.5 * vignette + 2.5, 19.0 * vignette + 4.0];
            let grain = (hash(i as u32) & 0xff) as f32 / 255.0 * 2.2 - 1.1;
            // A sprinkling of dust that belongs to no sample.
            let dust_h = hash(i as u32 ^ 0xA53C_9E11);
            let dust = if dust_h % 331 == 0 { 8.0 + (dust_h >> 20) as f32 / 4096.0 * 26.0 } else { 0.0 };
            let mut px = [0u8; 3];
            for c in 0..3 {
                let lit = |v: f32, k: f32| 1.0 - (-v * k).exp();
                let glow = 110.0 * lit(core[i][c], 0.05) + 80.0 * lit(rim[i][c], 0.2) + 40.0 * lit(veil[i][c], 0.55) + 3.0; // * lit(haze[i][c], 1.2);
                px[c] = (base[c] + grain + dust + glow).clamp(0.0, 255.0) as u8;
            }
            img.pixels[i] = Color32::from_rgb(px[0], px[1], px[2]);
        }
    }
    img
}

/// A round soft dot with a faint halo.
fn sprite_image() -> ColorImage {
    let mut img = ColorImage::new([SPRITE, SPRITE], Color32::TRANSPARENT);
    let h = SPRITE as f32 / 2.0;
    for y in 0..SPRITE {
        for x in 0..SPRITE {
            let (dx, dy) = ((x as f32 + 0.5 - h) / h, (y as f32 + 0.5 - h) / h);
            let r2 = dx * dx + dy * dy;
            let edge = (1.0 - r2).clamp(0.0, 1.0);
            let v = ((-r2 * 30.0).exp() + 0.2 * (-r2 * 5.0).exp()) * edge;
            let a = (v.min(1.0) * 255.0) as u8;
            img.pixels[y * SPRITE + x] = Color32::from_rgba_premultiplied(a, a, a, a);
        }
    }
    img
}

fn quad(mesh: &mut Mesh, c: Pos2, half: f32, color: Color32) {
    let i = mesh.vertices.len() as u32;
    for (dx, dy, u, v) in [(-1.0, -1.0, 0.0, 0.0), (1.0, -1.0, 1.0, 0.0), (1.0, 1.0, 1.0, 1.0), (-1.0, 1.0, 0.0, 1.0)] {
        mesh.vertices.push(Vertex { pos: pos2(c.x + dx * half, c.y + dy * half), uv: pos2(u, v), color });
    }
    mesh.indices.extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
}

fn line_quad(mesh: &mut Mesh, a: Pos2, b: Pos2, half: f32, color: Color32) {
    let d = b - a;
    let len = d.length();
    if len < 0.01 {
        return;
    }
    let n = vec2(-d.y, d.x) / len * half;
    let i = mesh.vertices.len() as u32;
    for p in [a + n, b + n, b - n, a - n] {
        mesh.vertices.push(Vertex { pos: p, uv: WHITE_UV, color });
    }
    mesh.indices.extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
}

impl MapView {
    pub fn new() -> Self {
        Self { zoom: 1.0, centre: [0.5, 0.5], sprite: None, nebula: None, cache: None, drag: Drag::None, hover: None, hint: None }
    }

    fn clamp_view(&mut self) {
        self.zoom = self.zoom.clamp(1.0, 14.0);
        let m = 0.5 / self.zoom;
        self.centre[0] = self.centre[0].clamp(m, 1.0 - m);
        self.centre[1] = self.centre[1].clamp(m, 1.0 - m);
    }

    /// Map position (0..1) of a frame.
    pub fn frame_pos(atlas: &Atlas, pt: u32) -> [f32; 2] {
        [atlas.x[pt as usize] / ASPECT, atlas.y[pt as usize]]
    }

    /// Draws the chart and handles the pointer. Returns true when the patch was edited.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, a: &mut MapArgs) -> bool {
        let ctx = ui.ctx().clone();
        let atlas = a.atlas;
        let mute: [bool; NUM_LAYERS] = std::array::from_fn(|i| a.patch.layers[i].mute);
        let mut edited = false;

        // --- pointer ---
        let resp = ui.interact(rect, Id::new("chart"), Sense::click_and_drag());
        let (pressed, down, pointer, scroll, ctrl) = ui.input(|i| {
            (i.pointer.button_pressed(PointerButton::Primary), i.pointer.primary_down(), i.pointer.latest_pos(), i.smooth_scroll_delta.y, i.modifiers.command || i.modifiers.ctrl)
        });
        // The layout faders and the zoom read-out in the corner are controls of their own, not
        // part of the chart.
        let tools = Rect::from_min_max(pos2(rect.max.x - 252.0, rect.min.y + 5.0), pos2(rect.max.x - 6.0, rect.min.y + 27.0));
        let reset_rect = Rect::from_min_size(pos2(rect.max.x - 12.0 - 74.0, rect.min.y + 31.0), vec2(74.0, 16.0));
        let on_tools = |p: &Pos2| tools.contains(*p) || (self.zoom > 1.01 && reset_rect.contains(*p));
        let inside = pointer.filter(|p| rect.contains(*p) && resp.contains_pointer() && !on_tools(p));
        if let (Some(p), true) = (inside, scroll != 0.0) {
            let before = View { rect, zoom: self.zoom, centre: self.centre }.from_screen(p);
            self.zoom = (self.zoom * (scroll * 0.004).exp()).clamp(1.0, 14.0);
            let after = View { rect, zoom: self.zoom, centre: self.centre }.from_screen(p);
            self.centre[0] += before[0] - after[0];
            self.centre[1] += before[1] - after[1];
            self.clamp_view();
        }
        if resp.dragged_by(PointerButton::Secondary) || resp.dragged_by(PointerButton::Middle) || (self.drag == Drag::Pan && down) {
            let d = resp.drag_delta();
            self.centre[0] -= d.x / rect.width() / self.zoom;
            self.centre[1] -= d.y / rect.height() / self.zoom;
            self.clamp_view();
        }
        let view = View { rect, zoom: self.zoom, centre: self.centre };
        let node_at = |patch: &Patch, p: Pos2| -> Option<usize> {
            patch.nodes.iter().position(|n| (view.to_screen(n[0], n[1]) - p).length() < 11.0)
        };

        // Nearest frame under the pointer, for the readout.
        self.hover = None;
        if let Some(p) = inside {
            let m = view.from_screen(p);
            let mut near = [(0u32, 0f32); 1];
            if atlas.nearest(m[0] * ASPECT, m[1], &atlas.all(), &mut near) > 0 {
                let q = Self::frame_pos(atlas, near[0].0);
                if (view.to_screen(q[0], q[1]) - p).length() < 16.0 {
                    self.hover = Some(near[0].0);
                }
            }
        }

        if let (Some(p), true) = (inside, pressed) {
            // A gesture whose release never arrived is closed before the next one begins.
            if self.drag == Drag::Play {
                a.setter.end_set_parameter(&a.params.cursor_x);
                a.setter.end_set_parameter(&a.params.cursor_y);
                a.shared.engine.send(Command::NoteOff { note: MOUSE_NOTE });
            }
            self.drag = Drag::None;
            let hit = if a.mode == Mode::Path { node_at(a.patch, p) } else { None };
            if ctrl {
                self.drag = Drag::Pan;
            } else if let Some(i) = hit {
                self.drag = Drag::Node(i);
            } else {
                self.drag = Drag::Play;
                let m = view.from_screen(p);
                let m = [m[0].clamp(0.0, 1.0), m[1].clamp(0.0, 1.0)];
                a.setter.begin_set_parameter(&a.params.cursor_x);
                a.setter.begin_set_parameter(&a.params.cursor_y);
                a.setter.set_parameter(&a.params.cursor_x, m[0]);
                a.setter.set_parameter(&a.params.cursor_y, m[1]);
                if a.patch.click_to_play {
                    a.shared.engine.send(Command::NoteOn { note: MOUSE_NOTE, vel: 0.8, pos: m });
                }
            }
        }
        match self.drag {
            Drag::Play => {
                if down {
                    if let Some(p) = pointer {
                        let m = view.from_screen(p);
                        a.setter.set_parameter(&a.params.cursor_x, m[0].clamp(0.0, 1.0));
                        a.setter.set_parameter(&a.params.cursor_y, m[1].clamp(0.0, 1.0));
                    }
                } else {
                    a.setter.end_set_parameter(&a.params.cursor_x);
                    a.setter.end_set_parameter(&a.params.cursor_y);
                    a.shared.engine.send(Command::NoteOff { note: MOUSE_NOTE });
                    self.drag = Drag::None;
                }
            }
            Drag::Node(i) => {
                if down {
                    if let (Some(p), Some(n)) = (pointer, a.patch.nodes.get_mut(i)) {
                        let m = view.from_screen(p);
                        let m = [m[0].clamp(0.0, 1.0), m[1].clamp(0.0, 1.0)];
                        if *n != m {
                            *n = m;
                            edited = true;
                        }
                    }
                } else {
                    self.drag = Drag::None;
                }
            }
            Drag::Pan => {
                if !down {
                    self.drag = Drag::None;
                }
            }
            Drag::None => {}
        }
        if a.mode == Mode::Path && resp.double_clicked() {
            if let Some(p) = pointer {
                match node_at(a.patch, p) {
                    Some(i) => {
                        if a.patch.nodes.len() > 2 {
                            a.patch.nodes.remove(i);
                            edited = true;
                        }
                    }
                    None if a.patch.nodes.len() < MAX_NODES => {
                        // Insert into the segment the click is closest to.
                        let m = view.from_screen(p);
                        let n = a.patch.nodes.len();
                        let closed = a.params.path_dir.value() == PathDir::Loop;
                        let segs = if closed { n } else { n - 1 };
                        let mut best = (f32::MAX, n);
                        for s in 0..segs {
                            let (p0, p1) = (a.patch.nodes[s], a.patch.nodes[(s + 1) % n]);
                            let (ax, ay) = ((p1[0] - p0[0]) * ASPECT, p1[1] - p0[1]);
                            let (bx, by) = ((m[0] - p0[0]) * ASPECT, m[1] - p0[1]);
                            let t = ((ax * bx + ay * by) / (ax * ax + ay * ay).max(1e-9)).clamp(0.0, 1.0);
                            let d = (bx - ax * t).powi(2) + (by - ay * t).powi(2);
                            if d < best.0 {
                                best = (d, s + 1);
                            }
                        }
                        a.patch.nodes.insert(best.1, [m[0].clamp(0.0, 1.0), m[1].clamp(0.0, 1.0)]);
                        edited = true;
                    }
                    None => {}
                }
            }
        }

        // --- textures and cached meshes ---
        let sprite = self.sprite.get_or_insert_with(|| ctx.load_texture("star", sprite_image(), TextureOptions::LINEAR)).id();
        if self.nebula.as_ref().map(|n| n.0 != atlas.id || n.1 != mute || n.2 != a.ranges).unwrap_or(true) {
            let tex = ctx.load_texture("nebula", nebula_image(atlas, &mute, &a.ranges), TextureOptions::LINEAR);
            self.nebula = Some((atlas.id, mute, a.ranges, tex));
        }
        let key = CacheKey {
            atlas: atlas.id,
            rect: [rect.min.x as i32, rect.min.y as i32, rect.max.x as i32, rect.max.y as i32],
            zoom: self.zoom.to_bits(),
            centre: [self.centre[0].to_bits(), self.centre[1].to_bits()],
            mute,
            ranges: a.ranges,
            threads: a.patch.show_threads,
        };
        if self.cache.as_ref().map(|c| c.key != key).unwrap_or(true) {
            let mut stars = Mesh::with_texture(sprite);
            let mut threads = Mesh::default();
            let size = self.zoom.powf(0.55);
            let grow = rect.expand(12.0);
            for l in 0..NUM_LAYERS {
                let Some(layer) = atlas.layers[l].as_ref() else { continue };
                let mut last: Option<Pos2> = None;
                for f in 0..layer.n_frames {
                    let i = atlas.start[l] + f;
                    // Muted layers and slices outside a layer's section stay visible, faintly.
                    let out = (i as u32) < a.ranges[l].0 || (i as u32) >= a.ranges[l].1;
                    let dim = if out { 0.13 } else if mute[l] { 0.22 } else { 1.0 };
                    let p = view.to_screen(atlas.x[i] / ASPECT, atlas.y[i]);
                    if key.threads {
                        if let Some(q) = last {
                            let len = (p - q).length();
                            if (grow.contains(p) || grow.contains(q)) && len < rect.width() * 0.5 * self.zoom {
                                // Long leaps are drawn fainter so the texture stays readable.
                                let fade = 1.0 / (1.0 + len / (36.0 * size));
                                line_quad(&mut threads, q, p, 0.5, glow(LAYER[l], 0.17 * fade * dim));
                            }
                        }
                        last = Some(p);
                    }
                    if !grow.contains(p) {
                        continue;
                    }
                    let loud = layer.loud[f];
                    // Bright timbres burn whiter, loud ones larger.
                    let col = mix(LAYER[l], Color32::WHITE, 0.05 + 0.45 * layer.bright[f] * layer.bright[f]);
                    quad(&mut stars, p, (1.7 + 3.4 * loud * loud) * size, glow(col, (0.22 + 0.5 * loud) * dim));
                }
            }
            self.cache = Some(Cache { key, stars, threads });
        }

        // --- paint ---
        let p = ui.painter_at(rect);
        if let Some((_, _, _, tex)) = &self.nebula {
            let (u0, v0) = (self.centre[0] - 0.5 / self.zoom, self.centre[1] - 0.5 / self.zoom);
            let uv = Rect::from_min_size(pos2(u0, v0), vec2(1.0 / self.zoom, 1.0 / self.zoom));
            p.image(tex.id(), rect, uv, Color32::WHITE);
        }
        if let Some(cache) = &self.cache {
            p.add(Shape::mesh(cache.threads.clone()));
            p.add(Shape::mesh(cache.stars.clone()));
        }

        // Mode furniture.
        let cursor = [a.params.cursor_x.value(), a.params.cursor_y.value()];
        let cur = view.to_screen(cursor[0], cursor[1]);
        let unit = rect.height() * self.zoom; // screen pixels per map unit
        match a.mode {
            Mode::Orbit => {
                let rad = a.params.orbit_radius.value() * 0.5;
                let shape = a.params.orbit_shape.value();
                let minor = rad * (1.0 - shape.abs() * 0.85);
                let lean = shape * 0.7;
                let pts: Vec<Pos2> = (0..=72)
                    .map(|i| {
                        let t = i as f32 / 72.0 * TAU;
                        let (ex, ey) = (rad * t.cos(), minor * t.sin());
                        pos2(cur.x + (ex * lean.cos() - ey * lean.sin()) * unit, cur.y + (ex * lean.sin() + ey * lean.cos()) * unit)
                    })
                    .collect();
                p.add(Shape::line(pts, stroke(1.0, alpha(a.accent, 0.38))));
                // Where a note starts on the orbit.
                let t = a.params.start.value() * TAU;
                let (ex, ey) = (rad * t.cos(), minor * t.sin());
                let q = pos2(cur.x + (ex * lean.cos() - ey * lean.sin()) * unit, cur.y + (ex * lean.sin() + ey * lean.cos()) * unit);
                p.circle_filled(q, 3.2, a.accent);
                p.circle_stroke(q, 6.5, stroke(1.0, alpha(a.accent, 0.5)));
            }
            Mode::Path => {
                let closed = a.params.path_dir.value() == PathDir::Loop;
                let curve = a.params.path_curve.value();
                let pts: Vec<Pos2> = (0..=160)
                    .map(|i| {
                        let q = path_point(&a.patch.nodes, i as f32 / 160.0, closed, curve);
                        view.to_screen(q[0], q[1])
                    })
                    .collect();
                p.add(Shape::line(pts, stroke(1.2, alpha(a.accent, 0.6))));
                // Where a note starts on the path.
                let s0 = a.params.start.value();
                let u = if a.params.path_dir.value() == PathDir::Bounce { 1.0 - (2.0 * s0 - 1.0).abs() } else { s0 };
                let q = path_point(&a.patch.nodes, u, closed, curve);
                let q = view.to_screen(q[0], q[1]);
                p.circle_filled(q, 3.2, a.accent);
                p.circle_stroke(q, 9.0, stroke(1.0, alpha(a.accent, 0.55)));
                for (i, n) in a.patch.nodes.iter().enumerate() {
                    let c = view.to_screen(n[0], n[1]);
                    let hot = self.drag == Drag::Node(i) || inside.map(|q| (q - c).length() < 11.0).unwrap_or(false);
                    let s = if hot { 6.5 } else { 5.0 };
                    let diamond = vec![pos2(c.x, c.y - s), pos2(c.x + s, c.y), pos2(c.x, c.y + s), pos2(c.x - s, c.y)];
                    p.add(Shape::convex_polygon(diamond, BG, stroke(1.3, if hot { Color32::WHITE } else { a.accent })));
                }
            }
            _ => {}
        }

        // Voices: the frames each one is made of, joined to where it is.
        let mut overlay = Mesh::with_texture(sprite);
        // An audition shows where in the chart the moment being heard lives.
        if let Some((l, t)) = a.viz.preview.filter(|_| a.viz.base_id == atlas.base_id) {
            if let Some(layer) = atlas.layers[l].as_ref() {
                let f = layer.time.partition_point(|&ft| ft < t).min(layer.n_frames - 1);
                let q = Self::frame_pos(atlas, atlas.point(l, f));
                let q = view.to_screen(q[0], q[1]);
                quad(&mut overlay, q, 30.0, glow(mix(LAYER[l], Color32::WHITE, 0.4), 0.9));
                p.circle_stroke(q, 9.0, stroke(1.3, Color32::WHITE));
                p.circle_stroke(q, 13.0, stroke(1.0, alpha(LAYER[l], 0.8)));
            }
        }
        if a.viz.base_id == atlas.base_id {
            for v in a.viz.voices.iter().filter(|v| v.active) {
                let c = view.to_screen(v.x, v.y);
                let level = v.level.clamp(0.0, 1.0).sqrt();
                let wmax = v.w[..v.n as usize].iter().fold(1e-6f32, |m, w| m.max(*w));
                for j in 0..v.n as usize {
                    let pt = v.pts[j];
                    if pt as usize >= atlas.len() {
                        continue;
                    }
                    let q = Self::frame_pos(atlas, pt);
                    let q = view.to_screen(q[0], q[1]);
                    let w = (v.w[j] / wmax).clamp(0.0, 1.0);
                    let col = LAYER[atlas.layer_of[pt as usize] as usize];
                    p.line_segment([c, q], stroke(1.0, alpha(mix(col, Color32::WHITE, 0.4), 0.55 * w * level)));
                    quad(&mut overlay, q, 11.0 + 8.0 * w, glow(mix(col, Color32::WHITE, 0.55), (0.3 + 0.6 * w) * level));
                }
                quad(&mut overlay, c, 22.0 + 16.0 * level, glow(a.accent, 0.42 * level));
            }
        }
        p.add(Shape::mesh(overlay));
        for v in a.viz.voices.iter().filter(|v| v.active && a.viz.base_id == atlas.base_id) {
            let c = view.to_screen(v.x, v.y);
            p.circle_filled(c, 2.2, Color32::WHITE);
        }

        // Cursor reticle: where notes land.
        if a.mode != Mode::Path {
            let pulse = 0.5 + 0.5 * ((a.time * 1.3) as f32 * TAU).sin();
            let r = 11.0;
            p.circle_stroke(cur, r, stroke(1.0, alpha(a.accent, 0.75)));
            p.circle_stroke(cur, r + 4.0 + 2.0 * pulse, stroke(1.0, alpha(a.accent, 0.12 + 0.1 * (1.0 - pulse))));
            for k in 0..4 {
                let t = k as f32 * TAU / 4.0;
                let d = vec2(t.cos(), t.sin());
                p.line_segment([cur + d * (r - 3.5), cur + d * (r + 5.0)], stroke(1.0, alpha(a.accent, 0.9)));
            }
        }

        // Frame, ticks and readouts.
        let p = ui.painter();
        p.rect_stroke(rect, 2.0, stroke(1.0, LINE), egui::StrokeKind::Outside);
        for i in 1..36 {
            let x = rect.min.x + rect.width() * i as f32 / 36.0;
            let len = if i % 6 == 0 { 6.0 } else { 3.0 };
            p.line_segment([pos2(x, rect.max.y), pos2(x, rect.max.y - len)], stroke(1.0, alpha(TEXT_DIM, 0.45)));
            p.line_segment([pos2(x, rect.min.y), pos2(x, rect.min.y + len)], stroke(1.0, alpha(TEXT_DIM, 0.45)));
        }
        for i in 1..24 {
            let y = rect.min.y + rect.height() * i as f32 / 24.0;
            let len = if i % 6 == 0 { 6.0 } else { 3.0 };
            p.line_segment([pos2(rect.min.x, y), pos2(rect.min.x + len, y)], stroke(1.0, alpha(TEXT_DIM, 0.45)));
            p.line_segment([pos2(rect.max.x, y), pos2(rect.max.x - len, y)], stroke(1.0, alpha(TEXT_DIM, 0.45)));
        }
        let pad = 12.0;
        let layers_in_use = atlas.layers.iter().flatten().count();
        if !atlas.is_empty() {
            let s = format!("{} frames  /  {} {}", atlas.len(), layers_in_use, if layers_in_use == 1 { "sample" } else { "samples" });
            caps(p, pos2(rect.min.x + pad, rect.min.y + pad + 3.0), Align2::LEFT_CENTER, &s, 9.0, alpha(TEXT_DIM, 0.9));
        }
        text(
            p,
            pos2(rect.max.x - pad, rect.max.y - pad - 2.0),
            Align2::RIGHT_CENTER,
            &format!("x {:.3}   y {:.3}", cursor[0], cursor[1]),
            body(10.0),
            alpha(TEXT_DIM, 0.9),
            0.4,
        );
        if let Some(pt) = self.hover {
            let (l, f) = atlas.frame_of(pt);
            if let Some(layer) = atlas.layers[l].as_ref() {
                let r = caps(p, pos2(rect.min.x + pad, rect.max.y - pad - 2.0), Align2::LEFT_CENTER, LAYER_NAME[l], 10.0, LAYER[l]);
                let t = layer.time[f];
                let s = format!("{}   {}:{:05.2}", layer.name, (t / 60.0) as u32, t % 60.0);
                text(p, pos2(r.max.x + 10.0, rect.max.y - pad - 2.0), Align2::LEFT_CENTER, &s, body(10.0), TEXT, 0.4);
                let q = Self::frame_pos(atlas, pt);
                p.circle_stroke(view.to_screen(q[0], q[1]), 6.0, stroke(1.0, alpha(Color32::WHITE, 0.6)));
            }
        }
        // Layout controls.
        self.hint = None;
        {
            let p = ui.painter();
            p.rect_filled(tools, 3.0, alpha(BG, 0.62));
            let y = tools.center().y;
            let several = layers_in_use > 1;
            let t2 = Rect::from_min_max(pos2(tools.max.x - 64.0, y - 8.0), pos2(tools.max.x - 10.0, y + 8.0));
            let l2 = caps(p, pos2(t2.min.x - 9.0, y), Align2::RIGHT_CENTER, "mingle", 8.5, if several { TEXT_DIM } else { TEXT_FAINT });
            let t1 = Rect::from_min_max(pos2(l2.min.x - 16.0 - 54.0, y - 8.0), pos2(l2.min.x - 16.0, y + 8.0));
            caps(p, pos2(t1.min.x - 9.0, y), Align2::RIGHT_CENTER, "scatter", 8.5, TEXT_DIM);
            if fader(ui, a.setter, &a.params.scatter, t1, alpha(a.accent, 0.9)).hovered() {
                self.hint = Some("Scatter: from clusters as they fall to slices spread evenly over the whole chart. Double-click for the default.");
            }
            if fader(ui, a.setter, &a.params.mingle, t2, alpha(a.accent, if several { 0.9 } else { 0.3 })).hovered() {
                self.hint = Some(if several {
                    "Mingle: from each sample keeping to itself to samples interleaved, matched by how each slice differs from the rest of its own sample."
                } else {
                    "Mingle interleaves different samples on the chart. It needs at least two."
                });
            }
        }
        if self.zoom > 1.01 {
            let r = reset_rect;
            let resp = ui.interact(r, Id::new("zoom-reset"), Sense::click());
            let col = if resp.hovered() { TEXT } else { TEXT_DIM };
            caps(ui.painter(), pos2(r.max.x, r.center().y), Align2::RIGHT_CENTER, &format!("x{:.1}  reset", self.zoom), 9.0, col);
            if resp.clicked() {
                self.zoom = 1.0;
                self.clamp_view();
            }
        }

        // Analysis in progress, or nothing loaded.
        let p = ui.painter_at(rect);
        if a.status.busy {
            p.rect_filled(rect, 0.0, alpha(BG, 0.6));
            let c = rect.center();
            text(&p, pos2(c.x, c.y - 10.0), Align2::CENTER_CENTER, &a.status.message, display(30.0), TEXT, 0.5);
            let w = 180.0;
            p.line_segment([pos2(c.x - w / 2.0, c.y + 18.0), pos2(c.x + w / 2.0, c.y + 18.0)], stroke(1.0, LINE));
            p.line_segment([pos2(c.x - w / 2.0, c.y + 18.0), pos2(c.x - w / 2.0 + w * a.status.progress.clamp(0.0, 1.0), c.y + 18.0)], stroke(1.5, a.accent));
        } else if atlas.is_empty() {
            let c = rect.center();
            text(&p, pos2(c.x, c.y - 8.0), Align2::CENTER_CENTER, "an empty sky", display(30.0), TEXT_DIM, 0.5);
            caps(&p, pos2(c.x, c.y + 20.0), Align2::CENTER_CENTER, "load a sample into one of the layers below", 9.0, TEXT_FAINT);
        }
        edited
    }
}
