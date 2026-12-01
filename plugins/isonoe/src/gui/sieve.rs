//! The sieve: what goes in, the notes it is sifted onto, and what comes out.
//!
//! Three bands share one pitch axis. In the middle lies a keyboard with the landing notes inked
//! in. Above it the incoming sound is drawn upwards in pencil; below it the outgoing sound runs
//! downwards, in red ink where it sits on a landing note and in pencil where it does not.

use std::sync::Arc;

use nih_plug::prelude::{Param, ParamSetter};
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, ColorImage, Id, Rect, Sense, StrokeKind, TextureHandle, TextureOptions, Ui};
use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};

use super::theme::*;
use crate::params::IsonoeParams;
use crate::scales::{NoteMode, PitchMap, NOTE_NAMES};

/// The colour of the chart's own paper.
const SHEET: Color32 = PAPER_LIGHT;
use crate::shared::Shared;

/// The lowest note shown, and how many.
pub const NOTE_MIN: i32 = 21;
pub const CELLS: usize = 108;
const FFT: usize = 16384;
const IN_H: usize = 118;
const KEY_H: f32 = 28.0;
const BLACK: [bool; 12] = [false, true, false, true, false, false, true, false, true, false, true, false];

pub struct Sieve {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    dry: Vec<f32>,
    wet: Vec<f32>,
    buf: Vec<f32>,
    spec: Vec<Complex32>,
    scratch: Vec<Complex32>,
    mag: Vec<f32>,
    /// For every pixel column, the span of bins it covers and a tilt that lifts the treble.
    cols: Vec<(f32, f32, f32)>,
    cols_for: (u32, u32, usize),
    images: [ColorImage; 2],
    textures: Option<[TextureHandle; 2]>,
    last_pos: usize,
    drag: Option<usize>,
}

#[derive(Default)]
pub struct SieveEvents {
    /// A pitch class was clicked on the keyboard.
    pub toggled: Option<usize>,
    /// A pitch class was right-clicked on the keyboard.
    pub rooted: Option<usize>,
    pub hint: Option<String>,
}

pub fn note_name(note: i32) -> String {
    format!("{}{}", NOTE_NAMES[note.rem_euclid(12) as usize], note.div_euclid(12) - 2)
}

impl Sieve {
    pub fn new() -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT);
        Self {
            window: (0..FFT).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT as f32).cos()).collect(),
            dry: vec![0.0; FFT],
            wet: vec![0.0; FFT],
            buf: vec![0.0; FFT],
            spec: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            mag: vec![0.0; FFT / 2 + 1],
            fft,
            cols: Vec::new(),
            cols_for: (0, 0, 0),
            images: [ColorImage::new([1, 1], Color32::BLACK), ColorImage::new([1, 1], Color32::BLACK)],
            textures: None,
            last_pos: usize::MAX,
            drag: None,
        }
    }

    /// To be called when the editor opens in a new window, where the old textures do not exist.
    pub fn forget_textures(&mut self) {
        self.textures = None;
    }

    fn layout(&mut self, width: usize, out_h: usize, sr: f32, ref_hz: f32) {
        let key = (sr as u32, ref_hz.to_bits(), width);
        if self.cols_for == key && self.images[1].size == [width, out_h] {
            return;
        }
        self.cols_for = key;
        let per = CELLS as f32 / width as f32;
        let bin = |pitch: f32| ref_hz * ((pitch - 69.0) / 12.0).exp2() * FFT as f32 / sr;
        self.cols = (0..width)
            .map(|c| {
                let p = NOTE_MIN as f32 - 0.5 + c as f32 * per;
                let hz = ref_hz * ((p + per * 0.5 - 69.0) / 12.0).exp2();
                (bin(p), bin(p + per), 3.0 * (hz / 1000.0).log2())
            })
            .collect();
        self.images = [ColorImage::new([width, IN_H], SHEET), ColorImage::new([width, out_h], SHEET)];
    }

    /// The level in each pixel column, 0..1, of one signal.
    fn spectrum(&mut self, wet: bool, row: &mut [f32]) {
        let src = if wet { &self.wet } else { &self.dry };
        for i in 0..FFT {
            self.buf[i] = src[i] * self.window[i];
        }
        let _ = self.fft.process_with_scratch(&mut self.buf, &mut self.spec, &mut self.scratch);
        let top = (self.cols.last().map(|c| c.1).unwrap_or(0.0) as usize + 2).min(FFT / 2);
        for k in 0..=top {
            self.mag[k] = self.spec[k].norm();
        }
        for (v, &(b0, b1, tilt)) in row.iter_mut().zip(&self.cols) {
            let m = if b1 >= FFT as f32 / 2.0 - 1.0 {
                0.0
            } else if b1.floor() <= b0 {
                // Less than a bin wide: read between the two bins around the middle.
                let mid = 0.5 * (b0 + b1);
                let k = mid as usize;
                self.mag[k] + (self.mag[k + 1] - self.mag[k]) * (mid - k as f32)
            } else {
                (b0.ceil() as usize..=b1.floor() as usize).fold(0.0f32, |a, k| a.max(self.mag[k]))
            };
            let db = 20.0 * (m * 4.0 / FFT as f32 + 1e-9).log10() + tilt;
            *v = ((db + 80.0) / 62.0).clamp(0.0, 1.0);
        }
    }

    fn scroll(&mut self, shared: &Shared, map: &PitchMap, landing: &[(f32, f32)]) {
        let width = self.cols.len();
        let running = shared.position() != self.last_pos;
        self.last_pos = shared.position();
        let mut rows = [vec![0.0f32; width], vec![0.0f32; width]];
        if running {
            let (mut dry, mut wet) = (std::mem::take(&mut self.dry), std::mem::take(&mut self.wet));
            shared.latest(&mut dry, &mut wet);
            self.dry = dry;
            self.wet = wet;
            let [a, b] = &mut rows;
            self.spectrum(false, a);
            self.spectrum(true, b);
        }
        let per = CELLS as f32 / width as f32;

        // The input runs upwards from the keyboard: the newest row is the bottom one.
        let image = &mut self.images[0];
        image.pixels.copy_within(width.., 0);
        let at = image.pixels.len() - width;
        for (px, v) in image.pixels[at..].iter_mut().zip(&rows[0]) {
            *px = mix(SHEET, GRAPHITE, v * v * 0.9);
        }
        // The output runs downwards: the newest row is the top one.
        let image = &mut self.images[1];
        let len = image.pixels.len();
        image.pixels.copy_within(..len - width, width);
        for (c, (px, v)) in image.pixels[..width].iter_mut().zip(&rows[1]).enumerate() {
            let pitch = NOTE_MIN as f32 - 0.5 + (c as f32 + 0.5) * per;
            let note = pitch.round() as i32;
            let i = v * v;
            // With harmonics in use, landing spots are the harmonics, wherever they fall.
            let lands = if landing.is_empty() {
                map.lands_on(note)
            } else {
                let at = landing.partition_point(|e| e.0 < pitch);
                [at.wrapping_sub(1), at].iter().any(|&k| landing.get(k).is_some_and(|e| (e.0 - pitch).abs() < 0.3))
            };
            // Red ink where the sound sits on a landing note, deepening as it gets louder.
            *px = if lands { mix(SHEET, mix(RED, Color32::from_rgb(120, 16, 10), i * i), (i * 1.25).min(1.0)) } else { mix(SHEET, GRAPHITE, i * 0.55) };
        }
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, params: &IsonoeParams, shared: &Shared, map: &PitchMap, landing: &[(f32, f32)], setter: &ParamSetter) -> SieveEvents {
        let mut events = SieveEvents::default();
        let width = rect.width().round() as usize;
        let out_h = (rect.height() - KEY_H) as usize - IN_H;
        let sr = shared.sample_rate.load(std::sync::atomic::Ordering::Relaxed) as f32;
        let ref_hz = params.reference.value();
        self.layout(width, out_h, sr.max(8000.0), ref_hz);
        self.scroll(shared, map, landing);

        let ctx = ui.ctx().clone();
        let textures = self.textures.get_or_insert_with(|| {
            [ctx.load_texture("sieve-in", self.images[0].clone(), TextureOptions::NEAREST), ctx.load_texture("sieve-out", self.images[1].clone(), TextureOptions::NEAREST)]
        });
        textures[0].set(self.images[0].clone(), TextureOptions::NEAREST);
        textures[1].set(self.images[1].clone(), TextureOptions::NEAREST);

        let in_rect = Rect::from_min_size(rect.min, vec2(rect.width(), IN_H as f32));
        let key_rect = Rect::from_min_size(pos2(rect.min.x, in_rect.max.y), vec2(rect.width(), KEY_H));
        let out_rect = Rect::from_min_max(pos2(rect.min.x, key_rect.max.y), rect.max);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, SHEET);
        p.image(textures[0].id(), in_rect, uv, Color32::WHITE);
        p.image(textures[1].id(), out_rect, uv, Color32::WHITE);
        p.rect_filled(key_rect, 0.0, SHEET);

        let per = rect.width() / CELLS as f32;
        let x_of = |pitch: f32| rect.min.x + (pitch - (NOTE_MIN as f32 - 0.5)) * per;
        let pitch_of = |x: f32| NOTE_MIN as f32 - 0.5 + (x - rect.min.x) / per;
        let hz_of = |pitch: f32| ref_hz * ((pitch - 69.0) / 12.0).exp2();
        let pitch_of_hz = |hz: f32| 69.0 + 12.0 * (hz / ref_hz).log2();

        // The keyboard.
        let key_resp = ui.interact(key_rect, Id::new("sieve-keys"), Sense::click());
        let hover_class = key_resp.hover_pos().map(|pos| (pitch_of(pos.x).round() as i32).rem_euclid(12) as usize);
        let root = params.root.value() as usize;
        let held = shared.held();
        for i in 0..CELLS {
            let note = NOTE_MIN + i as i32;
            let class = note.rem_euclid(12) as usize;
            let cell = Rect::from_min_max(pos2(rect.min.x + i as f32 * per + 0.5, key_rect.min.y + 2.0), pos2(rect.min.x + (i + 1) as f32 * per - 0.5, key_rect.max.y - 2.0));
            let lit = map.lands_on(note);
            let is_root = class == root && map.exact.is_none();
            let c = cell.center();
            if held.has(note) {
                p.rect_filled(cell, 1.0, BLUE);
            } else if lit {
                p.rect_filled(cell, 1.0, if is_root { RED } else { INK });
            } else {
                // Not a landing note: an empty box, shorter for the black keys.
                let cell = if BLACK[class] { Rect::from_min_max(cell.min, pos2(cell.max.x, cell.max.y - 8.0)) } else { cell };
                p.rect(cell, 1.0, if BLACK[class] { RULE_SOFT } else { SHEET }, stroke(1.0, RULE), StrokeKind::Inside);
            }
            if hover_class == Some(class) {
                p.rect_stroke(cell.expand(1.0), 1.0, stroke(1.0, RED), StrokeKind::Outside);
            }
            let ink = if lit { PAPER_LIGHT } else { INK_SOFT };
            match map.mode[class] {
                NoteMode::Hold => {
                    p.line_segment([pos2(c.x - 2.0, c.y), pos2(c.x + 2.0, c.y)], stroke(1.5, if lit { PAPER_LIGHT } else { BLUE }));
                }
                NoteMode::Mute => {
                    p.line_segment([pos2(c.x - 2.5, c.y - 2.5), pos2(c.x + 2.5, c.y + 2.5)], stroke(1.3, ink));
                    p.line_segment([pos2(c.x - 2.5, c.y + 2.5), pos2(c.x + 2.5, c.y - 2.5)], stroke(1.3, ink));
                }
                NoteMode::Snap if map.route[class] != 0 => {
                    let d = map.route[class].signum() as f32 * 2.0;
                    p.line_segment([pos2(c.x - d, c.y - 3.0), pos2(c.x + d, c.y)], stroke(1.3, INK));
                    p.line_segment([pos2(c.x + d, c.y), pos2(c.x - d, c.y + 3.0)], stroke(1.3, INK));
                }
                _ => {}
            }
            if class == 0 {
                // An octave mark on the edge of the chart, and the octave's name.
                p.line_segment([pos2(cell.min.x - 0.5, rect.max.y - 7.0), pos2(cell.min.x - 0.5, rect.max.y)], stroke(1.0, INK));
                text(&p, pos2(cell.min.x + 3.0, rect.max.y - 2.0), Align2::LEFT_BOTTOM, &note_name(note), italic(11.0), INK_SOFT, 0.0);
            }
        }
        // The harmonics of the notes held, as marks hanging from the keyboard: longer the
        // stronger.
        for &(pitch, weight) in landing {
            let x = x_of(pitch);
            if x > rect.min.x && x < rect.max.x && pitch.fract() != 0.0 {
                p.line_segment([pos2(x, key_rect.max.y - 9.0), pos2(x, key_rect.max.y - 9.0 + 2.0 + 7.0 * weight.min(1.0))], stroke(1.5, RED));
            }
        }
        if let Some(class) = hover_class {
            if key_resp.clicked() {
                events.toggled = Some(class);
            }
            if key_resp.secondary_clicked() {
                events.rooted = Some(class);
            }
            events.hint = Some(format!("{} — click to let sounds land on this note or keep them off it; right-click to make it the root", NOTE_NAMES[class]));
        }
        p.rect_stroke(rect, 0.0, stroke(1.0, INK), StrokeKind::Outside);
        p.line_segment([key_rect.left_top(), key_rect.right_top()], stroke(1.0, RULE));
        p.line_segment([key_rect.left_bottom(), key_rect.right_bottom()], stroke(1.0, RULE));

        // The working range: two edges to drag, and shade over what lies outside.
        let lo_pitch = pitch_of_hz(params.lo.value());
        let hi_pitch = pitch_of_hz(params.hi.value());
        let edges = [x_of(lo_pitch).clamp(rect.min.x, rect.max.x), x_of(hi_pitch).clamp(rect.min.x, rect.max.x)];
        // What lies outside is washed out and hatched, like a part of a chart not in use.
        for region in [Rect::from_min_max(rect.min, pos2(edges[0], rect.max.y)), Rect::from_min_max(pos2(edges[1], rect.min.y), rect.max)] {
            if region.width() < 1.0 {
                continue;
            }
            p.rect_filled(region, 0.0, alpha(PAPER, 0.9));
            let clipped = p.with_clip_rect(region);
            let mut x = region.min.x - rect.height();
            while x < region.max.x {
                clipped.line_segment([pos2(x, rect.max.y), pos2(x + rect.height(), rect.min.y)], stroke(1.0, alpha(INK_FAINT, 0.55)));
                x += 7.0;
            }
        }
        for (pane, name) in [(in_rect, "what comes in"), (out_rect, "what goes out")] {
            let at = pos2(rect.max.x - 8.0, if pane == in_rect { pane.min.y + 6.0 } else { pane.max.y - 6.0 });
            let align = if pane == in_rect { Align2::RIGHT_TOP } else { Align2::RIGHT_BOTTOM };
            let r = text(&p, at, align, name, italic(13.0), Color32::TRANSPARENT, 0.0);
            p.rect_filled(r.expand2(vec2(5.0, 1.0)), 0.0, alpha(SHEET, 0.85));
            text(&p, at, align, name, italic(13.0), INK, 0.0);
        }
        for (i, &x) in edges.iter().enumerate() {
            let mut hot = self.drag == Some(i);
            for (j, pane) in [in_rect, out_rect].into_iter().enumerate() {
                let grip = Rect::from_min_max(pos2(x - 6.0, pane.min.y), pos2(x + 6.0, pane.max.y));
                let resp = ui.interact(grip, Id::new(("sieve-edge", i, j)), Sense::click_and_drag());
                let param = if i == 0 { &params.lo } else { &params.hi };
                if resp.drag_started() {
                    setter.begin_set_parameter(param);
                    self.drag = Some(i);
                }
                if resp.dragged() {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        setter.set_parameter(param, hz_of(pitch_of(pos.x.clamp(rect.min.x, rect.max.x))));
                    }
                }
                if resp.drag_stopped() {
                    setter.end_set_parameter(param);
                    self.drag = None;
                }
                if resp.double_clicked() {
                    setter.begin_set_parameter(param);
                    setter.set_parameter_normalized(param, param.default_normalized_value());
                    setter.end_set_parameter(param);
                }
                if resp.hovered() || resp.dragged() {
                    hot = true;
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
            }
            let x = x.clamp(rect.min.x + 0.5, rect.max.x - 0.5);
            let col = if hot { RED } else { INK };
            p.line_segment([pos2(x, rect.min.y), pos2(x, key_rect.min.y)], stroke(1.0, col));
            p.line_segment([pos2(x, key_rect.max.y), pos2(x, rect.max.y)], stroke(1.0, col));
            let d = if i == 0 { 1.0 } else { -1.0 };
            p.add(egui::Shape::convex_polygon(vec![pos2(x, rect.min.y), pos2(x + 7.0 * d, rect.min.y), pos2(x, rect.min.y + 9.0)], col, egui::Stroke::NONE));
            if hot {
                let param = if i == 0 { &params.lo } else { &params.hi };
                let s = param.normalized_value_to_string(param.unmodulated_normalized_value(), true);
                let align = if i == 0 { Align2::LEFT_TOP } else { Align2::RIGHT_TOP };
                text(&p, pos2(x + 10.0 * d, rect.min.y + 22.0), align, &s, medium(12.0), INK, 0.0);
                events.hint = Some(format!("{} of the working range. Drag; double-click to reset. What lies outside passes untouched, or is removed (Outside, under Sound)", if i == 0 { "Low edge" } else { "High edge" }));
            }
        }

        // A readout under the pointer.
        if events.hint.is_none() {
            if let Some(pos) = ui.input(|i| i.pointer.hover_pos()).filter(|pos| in_rect.contains(*pos) || out_rect.contains(*pos)) {
                let pitch = pitch_of(pos.x);
                let note = pitch.round() as i32;
                p.line_segment([pos2(pos.x, rect.min.y), pos2(pos.x, rect.max.y)], stroke(1.0, alpha(INK, 0.25)));
                let hz = hz_of(pitch);
                let hz = if hz >= 1000.0 { format!("{:.2} kHz", hz / 1000.0) } else { format!("{hz:.0} Hz") };
                events.hint = Some(format!("{} {:+.0} ct, {}. Above the keyboard, what comes in; below it, what goes out, in red where it sits on a landing note.", note_name(note), (pitch - note as f32) * 100.0, hz));
            }
        }
        events
    }
}
