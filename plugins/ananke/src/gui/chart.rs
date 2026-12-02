//! The chart: frequency upwards, time to the right, the way whistlers are drawn. The arrival
//! curve lies on it in gold, with its echoes behind it; underneath runs a spectrogram of what
//! the line puts out, on the same scale, so a click going in is seen coming out along the curve.
//! As a resonator, the same chart shows the delay round the loop and the partials it gives.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use nih_plug::prelude::ParamSetter;
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, ColorImage, Id, Pos2, Rect, Sense, Shape, TextureHandle, TextureOptions, Ui};
use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};

use super::kit::set;
use super::theme::*;
use crate::dsp::curve::{note_hz, Kind, Law, Plan, F_MAX, F_MIN, MAX_SECONDS, OCTAVES, POINTS};
use crate::dsp::{Mode, Settings, LOWEST_NOTE};
use crate::params::{note_name, AnankeParams};
use crate::shared::{Shared, RING};

const COLS: usize = 424;
const ROWS: usize = 156;

/// A scrolling spectrogram of the wet signal, worked out here from the samples the audio thread
/// leaves in the ring.
struct Spectro {
    /// One byte of brightness per cell, columns as a ring.
    data: Vec<u8>,
    head: usize,
    cursor: usize,
    frac: f32,
    span: f32,
    sr: f32,
    hop: f32,
    nfft: usize,
    planner: RealFftPlanner<f32>,
    fft: Option<Arc<dyn RealToComplex<f32>>>,
    window: Vec<f32>,
    norm: f32,
    time: Vec<f32>,
    spectrum: Vec<Complex32>,
    /// For every row: its place among the bins, and the range of bins it covers.
    rows: Vec<(f32, usize, usize)>,
    image: ColorImage,
    lut: [Color32; 256],
}

impl Spectro {
    fn new() -> Self {
        let lut = std::array::from_fn(|i| {
            let v = (i as f32 / 255.0).powf(1.25);
            let middle = alpha(ELECTRIC, 0.6);
            if v < 0.55 {
                blend(Color32::TRANSPARENT, middle, v / 0.55)
            } else {
                blend(middle, ICE, (v - 0.55) / 0.45)
            }
        });
        Self { data: vec![0; COLS * ROWS], head: 0, cursor: 0, frac: 0.0, span: 0.0, sr: 0.0, hop: 1.0, nfft: 0, planner: RealFftPlanner::new(), fft: None, window: Vec::new(), norm: 1.0, time: Vec::new(), spectrum: Vec::new(), rows: Vec::new(), image: ColorImage::new([COLS, ROWS], Color32::TRANSPARENT), lut }
    }

    /// Sets how many seconds the width shows.
    fn configure(&mut self, span: f32, sr: f32, position: usize) {
        if span == self.span && sr == self.sr {
            return;
        }
        self.span = span;
        self.sr = sr;
        self.hop = (span * sr / COLS as f32).max(1.0);
        let nfft = ((self.hop * 6.0) as usize).next_power_of_two().clamp(512, 4096);
        if nfft != self.nfft {
            self.nfft = nfft;
            self.fft = Some(self.planner.plan_fft_forward(nfft));
            self.window = (0..nfft).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / nfft as f32).cos()).collect();
            self.norm = 2.0 / self.window.iter().sum::<f32>();
            self.time = vec![0.0; nfft];
            self.spectrum = vec![Complex32::default(); nfft / 2 + 1];
        }
        let top = (self.nfft / 2) as f32;
        let bin = |f: f32| (f * self.nfft as f32 / sr).min(top);
        self.rows = (0..ROWS)
            .map(|r| {
                let at = |u: f32| F_MIN * (OCTAVES * (1.0 - u / ROWS as f32)).exp2();
                let (hi, lo) = (bin(at(r as f32)), bin(at(r as f32 + 1.0)));
                (bin(at(r as f32 + 0.5)), lo.ceil() as usize, hi.floor() as usize)
            })
            .collect();
        self.data.fill(0);
        self.cursor = position;
        self.frac = 0.0;
    }

    fn update(&mut self, shared: &Shared) {
        let Some(fft) = self.fft.clone() else { return };
        let position = shared.position();
        let mut available = position.wrapping_sub(self.cursor) & (RING - 1);
        // What has scrolled out of sight, or out of the ring, is not worth working out.
        let reach = ((COLS as f32 * self.hop) as usize).min(RING - self.nfft - 1);
        if available > reach {
            self.cursor = position.wrapping_sub(reach) & (RING - 1);
            available = reach;
        }
        while available as f32 >= self.hop {
            self.frac += self.hop;
            let step = self.frac as usize;
            self.frac -= step as f32;
            self.cursor = (self.cursor + step) & (RING - 1);
            available -= step;
            shared.read(self.cursor, &mut self.time);
            for (v, w) in self.time.iter_mut().zip(&self.window) {
                *v *= w;
            }
            let _ = fft.process(&mut self.time, &mut self.spectrum);
            self.head = (self.head + 1) % COLS;
            let column = &mut self.data[self.head * ROWS..(self.head + 1) * ROWS];
            for (cell, (at, lo, hi)) in column.iter_mut().zip(&self.rows) {
                let level = if hi >= lo {
                    self.spectrum[*lo..=*hi].iter().map(|c| c.norm_sqr()).fold(0.0, f32::max).sqrt()
                } else {
                    // Rows finer than the bins: between the two nearest.
                    let i = (at.floor() as usize).min(self.spectrum.len() - 2);
                    let t = at - i as f32;
                    self.spectrum[i].norm() * (1.0 - t) + self.spectrum[i + 1].norm() * t
                };
                let db = 20.0 * (level * self.norm + 1e-9).log10();
                *cell = (((db + 86.0) / 74.0).clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
    }

    /// The picture, oldest column on the left.
    fn render(&mut self) -> &ColorImage {
        for x in 0..COLS {
            let column = &self.data[((self.head + 1 + x) % COLS) * ROWS..];
            for y in 0..ROWS {
                self.image.pixels[y * COLS + x] = self.lut[column[y] as usize];
            }
        }
        &self.image
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Draw,
    Low,
    High,
    Anchor,
}

pub struct Chart {
    spectro: Spectro,
    texture: Option<TextureHandle>,
    drag: Option<Drag>,
    /// The point last drawn, so that a fast stroke leaves no gaps.
    last: Option<(usize, f32)>,
    partials: Vec<f32>,
}

fn seconds(t: f32) -> String {
    if t >= 1.0 {
        format!("{t:.2} s")
    } else if t >= 0.1 {
        format!("{:.0} ms", t * 1000.0)
    } else {
        format!("{:.1} ms", t * 1000.0)
    }
}

fn hertz(f: f32) -> String {
    if f >= 1000.0 {
        format!("{:.2} kHz", f / 1000.0)
    } else {
        format!("{f:.0} Hz")
    }
}

/// The spans of time the chart can show, in seconds, and how far apart each is ruled.
pub const ZOOMS: [(f32, f32); 8] = [(0.1, 0.02), (0.25, 0.05), (0.5, 0.1), (1.0, 0.2), (2.0, 0.5), (4.0, 1.0), (8.0, 2.0), (16.0, 4.0)];

fn dashed(p: &egui::Painter, a: Pos2, b: Pos2, colour: Color32) {
    p.extend(Shape::dashed_line(&[a, b], stroke(1.0, colour), 4.0, 4.0));
}

impl Chart {
    pub fn new() -> Self {
        Self { spectro: Spectro::new(), texture: None, drag: None, last: None, partials: Vec::new() }
    }

    /// To be called when the editor opens in a new window, where the old texture does not exist.
    pub fn forget_textures(&mut self) {
        self.texture = None;
    }

    /// Draws the chart and handles the pointer on it. Gives a line about what is under the
    /// pointer, if anything.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, p: &AnankeParams, shared: &Shared, s: &Settings, zoom: usize, setter: &ParamSetter) -> Option<String> {
        let painter = ui.painter().clone();
        well(&painter, rect, 14.0);
        let inner = Rect::from_min_max(pos2(rect.left() + 52.0, rect.top() + 16.0), pos2(rect.right() - 18.0, rect.bottom() - 28.0));
        let sr = (shared.sample_rate.load(Ordering::Relaxed) as f32).max(8000.0);
        let fy = |f: f32| inner.bottom() - ((f.max(1.0) / F_MIN).log2() / OCTAVES).clamp(0.0, 1.0) * inner.height();
        let yf = |y: f32| F_MIN * (OCTAVES * ((inner.bottom() - y) / inner.height()).clamp(0.0, 1.0)).exp2();
        let path = s.mode == Mode::Path;
        let stereo = s.stereo.abs() > 1e-3;

        let note = s.notes[0].max(LOWEST_NOTE);
        let plans: [Plan; 2] = std::array::from_fn(|c| Plan::new(&if path { s.path_spec(c, sr) } else { s.loop_spec(note, c, sr) }));
        // The channel that is shown in full: the further one.
        let main = if s.stereo > 0.0 { 1 } else { 0 };
        let plan = &plans[main];
        let longest = plans.iter().map(Plan::longest).fold(0.0, f64::max) as f32;
        let echoing = path && s.feedback.abs() > 0.02;
        // The width always stands for the same time, whatever the distance is set to: a view that
        // followed the distance would jump about while it is being turned.
        let (span, tick) = ZOOMS[zoom.min(ZOOMS.len() - 1)];
        // Where a time lies (path), and where a share of the loop's length lies (resonator).
        let tx = |t: f32| inner.left() + t / span * inner.width();
        let rx = |rel: f32| inner.left() + rel * inner.width() * 0.9;

        // What is coming out, underneath everything.
        self.spectro.configure(span, sr, shared.position());
        self.spectro.update(shared);
        let image = self.spectro.render().clone();
        let texture = self.texture.get_or_insert_with(|| ui.ctx().load_texture("ananke-spectrogram", image.clone(), TextureOptions::LINEAR));
        texture.set(image, TextureOptions::LINEAR);
        painter.image(texture.id(), inner, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);

        // The ruling.
        for f in [20.0f32, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 20000.0] {
            let y = fy(f).round() + 0.5;
            painter.line_segment([pos2(inner.left(), y), pos2(inner.right(), y)], stroke(1.0, alpha(ICE, 0.07)));
            let label = if f >= 1000.0 { format!("{}k", f / 1000.0) } else { format!("{f}") };
            text(&painter, pos2(inner.left() - 9.0, y), Align2::RIGHT_CENTER, &label, mono(9.5), ICE_DIM, 0.0);
        }
        text(&painter, pos2(inner.left() - 9.0, inner.bottom() + 12.0), Align2::RIGHT_CENTER, "Hz", mono(9.0), alpha(ICE_DIM, 0.8), 0.0);
        if path {
            let mut t = 0.0;
            while t <= span * 1.001 {
                let x = tx(t).round() + 0.5;
                painter.line_segment([pos2(x, inner.top()), pos2(x, inner.bottom())], stroke(1.0, alpha(ICE, 0.06)));
                let label = if t == 0.0 { "0".to_string() } else if span >= 2.0 { format!("{t:.1} s") } else { format!("{:.0} ms", t * 1000.0) };
                // The last one must not run off the chart.
                let align = if x > inner.right() - 24.0 { Align2::RIGHT_CENTER } else { Align2::CENTER_CENTER };
                text(&painter, pos2(x.min(inner.right()), inner.bottom() + 12.0), align, &label, mono(9.5), ICE_DIM, 0.0);
                t += tick;
            }
            // With the tempo: a gold tick on the lower edge at every step of the note value.
            if p.sync.value() {
                let step = s.distance;
                if step / span * inner.width() >= 9.0 {
                    let mut t = step;
                    while t <= span * 1.001 {
                        let x = tx(t).round() + 0.5;
                        painter.line_segment([pos2(x, inner.bottom() - 7.0), pos2(x, inner.bottom())], stroke(1.5, GOLD));
                        painter.line_segment([pos2(x, inner.top()), pos2(x, inner.bottom() - 7.0)], stroke(1.0, alpha(GOLD, 0.1)));
                        t += step;
                    }
                }
            }
        } else {
            for (rel, label) in [(0.0, "0"), (0.5, "half"), (1.0, "once round")] {
                let x = rx(rel).round() + 0.5;
                painter.line_segment([pos2(x, inner.top()), pos2(x, inner.bottom())], stroke(1.0, alpha(ICE, 0.07)));
                text(&painter, pos2(x, inner.bottom() + 12.0), Align2::CENTER_CENTER, label, mono(9.5), ICE_DIM, 0.0);
            }
        }

        let clip = painter.with_clip_rect(inner.expand(1.0));
        const N: usize = 640;
        let freq = |i: usize| (F_MIN * (OCTAVES * i as f32 / N as f32).exp2()) as f64;
        let x_of = |plan: &Plan, f: f64, pass: usize| {
            let tau = plan.tau(f) as f32;
            if path {
                tx(pass as f32 * tau + (pass - 1) as f32 * s.echo)
            } else {
                rx(tau / plan.longest().max(1e-9) as f32)
            }
        };
        // A curve as one line, or as several where it jumps: at every step of a stepped curve, and
        // where a curve that repeats in every octave starts again.
        let broken = |plan: &Plan, x: &dyn Fn(usize) -> f32| -> Vec<Vec<Pos2>> {
            let mut lines = vec![Vec::new()];
            let (mut last_x, mut last_pos) = (f32::NAN, 0.0);
            for i in 0..=N {
                let (px, pos) = (x(i), plan.profile.pos(freq(i)));
                let y = fy(freq(i) as f32);
                let jump = (plan.profile.stepped() && (px - last_x).abs() > 0.5) || (s.curve.wrap && pos < last_pos);
                if jump && !lines.last().unwrap().is_empty() {
                    // Each piece runs up to where the next begins.
                    lines.last_mut().unwrap().push(pos2(last_x, y));
                    lines.push(Vec::new());
                }
                lines.last_mut().unwrap().push(pos2(px, y));
                (last_x, last_pos) = (px, pos);
            }
            lines.retain(|l| l.len() > 1);
            lines
        };
        let trace = |plan: &Plan, pass: usize| broken(plan, &|i| x_of(plan, freq(i), pass));

        if !path {
            // The partials: where the phase round the loop comes to a whole number of turns.
            plan.partials(&mut self.partials, 40);
            let f0 = note_hz(note as f64) as f32;
            for k in 1..=40 {
                let y = fy(f0 * k as f32);
                if f0 * k as f32 > F_MAX {
                    break;
                }
                clip.line_segment([pos2(inner.right() - 9.0, y), pos2(inner.right(), y)], stroke(1.0, alpha(ICE, 0.4)));
            }
            let mut labelled = f32::MAX;
            for (k, f) in self.partials.iter().enumerate() {
                if *f > F_MAX {
                    break;
                }
                let y = fy(*f);
                // The higher the partial, the fainter: up there they crowd together.
                let fade = (1.0 - k as f32 / 44.0).powi(2);
                clip.line_segment([pos2(inner.left(), y), pos2(inner.right() - 14.0, y)], stroke(1.0, alpha(GOLD, 0.13 * fade)));
                clip.line_segment([pos2(inner.left(), y), pos2(inner.left() + if k == 0 { 30.0 } else { 16.0 }, y)], stroke(if k == 0 { 2.0 } else { 1.5 }, alpha(GOLD, 0.25 + 0.75 * fade)));
                if labelled - y >= 11.0 && k < 16 {
                    text(&clip, pos2(inner.left() + if k == 0 { 36.0 } else { 22.0 }, y), Align2::LEFT_CENTER, &format!("{}", k + 1), mono(9.0), GOLD_HOT, 0.0);
                    labelled = y;
                }
            }
            // The other notes of the chord.
            for n in &s.notes[1..s.count.max(1)] {
                let y = fy(note_hz(*n as f64) as f32);
                clip.add(Shape::convex_polygon(vec![pos2(inner.left(), y - 4.0), pos2(inner.left() + 7.0, y), pos2(inner.left(), y + 4.0)], ICE_SOFT, egui::Stroke::NONE));
            }
        }

        // The curve before it was cut into steps.
        if plan.profile.stepped() {
            let full = if path { plan.unit() * if plan.profile.counted() { plan.profile.top() } else { 1.0 } } else { 0.0 };
            let amount = match s.loop_spec(note, main, sr).kind {
                Kind::Loop { amount, .. } => amount,
                _ => 0.0,
            };
            let mut points: Vec<Pos2> = Vec::new();
            for i in 0..=N {
                let pos = plan.profile.pos(freq(i));
                let base = plan.profile.base(pos) as f32;
                let at = pos2(if path { tx(base * full as f32) } else { rx(1.0 - amount * (1.0 - base)) }, fy(freq(i) as f32));
                if s.curve.wrap && i > 0 && pos < plan.profile.pos(freq(i - 1)) {
                    clip.add(Shape::line(std::mem::take(&mut points), stroke(1.0, alpha(ICE, 0.3))));
                }
                points.push(at);
            }
            clip.add(Shape::line(points, stroke(1.0, alpha(ICE, 0.3))));
        }
        // The echoes, each further spread and fainter.
        if echoing {
            for pass in (2..=7).rev() {
                let strength = s.feedback.abs().powi(pass as i32 - 1);
                if strength < 0.05 || tx((pass - 1) as f32 * s.echo) > inner.right() {
                    continue;
                }
                for line in trace(plan, pass) {
                    clip.add(Shape::line(line, stroke(1.4, alpha(GOLD, 0.75 * strength))));
                }
            }
        }
        // The nearer ear, when the two differ.
        if stereo {
            for line in trace(&plans[1 - main], 1) {
                clip.add(Shape::line(line, stroke(1.5, alpha(ICE, 0.85))));
            }
        }
        let lines = trace(plan, 1);
        // Steps are short strokes, and drawn heavier to be seen.
        let heavy = if plan.profile.stepped() { 1.5 } else { 0.0 };
        for (width, colour) in [(7.0 + heavy, alpha(GOLD, 0.13)), (3.5 + heavy, alpha(GOLD, 0.2)), (2.0 + heavy, GOLD)] {
            for line in &lines {
                clip.add(Shape::line(line.clone(), stroke(width, colour)));
            }
        }
        if stereo {
            let (near, far) = if main == 1 { ("L", "R") } else { ("R", "L") };
            let at = |plan: &Plan| pos2((x_of(plan, 30.0, 1) + 9.0).min(inner.right() - 8.0), fy(30.0) - 9.0);
            text(&clip, at(plan), Align2::CENTER_CENTER, far, semibold(10.0), GOLD_HOT, 0.0);
            text(&clip, at(&plans[1 - main]), Align2::CENTER_CENTER, near, semibold(10.0), ICE, 0.0);
        }

        // The pointer.
        let resp = ui.interact(inner, Id::new("chart"), Sense::click_and_drag());
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        let drawn = s.curve.law == Law::Drawn;
        let edges = !drawn && path && !s.curve.wrap;
        let anchor = (path && !plan.profile.counted()).then_some(s.anchor).flatten().map(|f| pos2(tx(plan.tau(f as f64) as f32), fy(f)));
        let over = |pos: Pos2| {
            if anchor.map(|a| (a - pos).length() < 11.0).unwrap_or(false) {
                Some(Drag::Anchor)
            } else if edges && (pos.y - fy(s.curve.lo)).abs() < 6.0 {
                Some(Drag::Low)
            } else if edges && (pos.y - fy(s.curve.hi)).abs() < 6.0 {
                Some(Drag::High)
            } else if drawn {
                Some(Drag::Draw)
            } else {
                None
            }
        };
        let hot = self.drag.or(pointer.filter(|_| resp.hovered()).and_then(over));
        if resp.drag_started() {
            self.drag = ui.input(|i| i.pointer.press_origin()).and_then(over);
            self.last = None;
            match self.drag {
                Some(Drag::Low) => setter.begin_set_parameter(&p.lo),
                Some(Drag::High) => setter.begin_set_parameter(&p.hi),
                Some(Drag::Anchor) => setter.begin_set_parameter(&p.anchor),
                _ => {}
            }
        }
        if let (Some(drag), Some(pos)) = (self.drag, pointer) {
            let f = yf(pos.y);
            match drag {
                Drag::Low => setter.set_parameter(&p.lo, f.clamp(20.0, (s.curve.hi / 2.0).min(5000.0))),
                Drag::High => setter.set_parameter(&p.hi, f.clamp((s.curve.lo * 2.0).max(200.0), 20000.0)),
                Drag::Anchor => setter.set_parameter(&p.anchor, f.clamp(20.0, 20000.0)),
                Drag::Draw => {
                    // Further right is later; where that puts the point on the curve depends on
                    // what the full width of the curve stands for.
                    let c = if path {
                        let full = plan.unit() as f32 * if plan.profile.counted() { plan.profile.top() as f32 } else { 1.0 };
                        (pos.x - inner.left()) / inner.width() * span / full.max(1e-6)
                    } else {
                        let amount = match s.loop_spec(note, main, sr).kind {
                            Kind::Loop { amount, .. } => amount.max(0.02),
                            _ => 1.0,
                        };
                        1.0 - (1.0 - (pos.x - inner.left()) / (inner.width() * 0.9)) / amount
                    };
                    let c = c.clamp(0.0, 1.0);
                    let value = if s.curve.reverse { 1.0 - c } else { c };
                    let index = (plan.profile.pos(f as f64) * (POINTS - 1) as f64).round() as usize;
                    let mut points = p.drawn.write();
                    points.resize(POINTS, 0.0);
                    let (from, start) = self.last.unwrap_or((index, value));
                    let (a, b) = (from.min(index), from.max(index));
                    for i in a..=b {
                        let t = if index == from { 1.0 } else { (i as f32 - from as f32) / (index as f32 - from as f32) };
                        points[i] = start + (value - start) * t;
                    }
                    self.last = Some((index, value));
                }
            }
        }
        if resp.drag_stopped() || (self.drag.is_some() && !ui.input(|i| i.pointer.primary_down())) {
            match self.drag.take() {
                Some(Drag::Low) => setter.end_set_parameter(&p.lo),
                Some(Drag::High) => setter.end_set_parameter(&p.hi),
                Some(Drag::Anchor) => setter.end_set_parameter(&p.anchor),
                _ => {}
            }
        }
        if resp.double_clicked() {
            match pointer.and_then(over) {
                Some(Drag::Low) => set(setter, &p.lo, 100.0),
                Some(Drag::High) => set(setter, &p.hi, 12000.0),
                _ => {}
            }
        }

        // The edges of the band the law is spread over.
        if edges {
            for (f, name, which) in [(s.curve.lo, "low", Drag::Low), (s.curve.hi, "high", Drag::High)] {
                let y = fy(f).round() + 0.5;
                let lit = hot == Some(which);
                dashed(&clip, pos2(inner.left(), y), pos2(inner.right(), y), alpha(if lit { GOLD_HOT } else { ICE }, if lit { 0.8 } else { 0.28 }));
                // The tab stays whole when its line is at the very top or bottom.
                let tab = Rect::from_min_size(pos2(inner.right() - 46.0, y.clamp(inner.top() + 8.0, inner.bottom() - 8.0) - 8.0), vec2(42.0, 16.0));
                painter.rect_filled(tab, 8.0, if lit { GOLD } else { mix(WELL_BOTTOM, ICE_DIM, 0.55) });
                caps(&painter, tab.center(), Align2::CENTER_CENTER, name, 8.5, if lit { INK } else { ICE });
            }
        }
        if let (Some(at), Some(f)) = (anchor, s.anchor) {
            let lit = hot == Some(Drag::Anchor);
            dashed(&clip, at, pos2(at.x, inner.bottom()), alpha(GOLD_HOT, 0.6));
            glow(&clip, at, 16.0, alpha(GOLD, 0.4));
            clip.circle_filled(at, 5.5, WELL_TOP);
            clip.circle_stroke(at, 5.5, stroke(2.0, if lit { Color32::WHITE } else { GOLD_HOT }));
            let label = format!("{} at {}", hertz(f), seconds(plan.tau(f as f64) as f32));
            let left = at.x > inner.right() - 130.0;
            text(&clip, pos2(at.x + if left { -11.0 } else { 11.0 }, at.y - 11.0), if left { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER }, &label, mono(10.0), GOLD_HOT, 0.0);
        }

        // A line of figures in the corner.
        let figures = if path {
            // Short: the row it stands in is shared with the laws.
            let mut line = format!("last arrival {}", seconds(longest));
            if longest > span * 1.001 {
                line.push_str(" (past the view)");
            } else if longest >= MAX_SECONDS - 1e-3 {
                line.push_str(" (longest)");
            }
            line
        } else {
            let f0 = note_hz(note as f64) as f32;
            let mut line = format!("{} {:.1} Hz", note_name(note as i32), f0);
            if let Some(second) = self.partials.get(1) {
                line.push_str(&format!("  partial 2 at {:.2} x", second / f0));
            }
            line
        };
        text(&painter, pos2(rect.right() - 268.0, rect.top() - 20.0), Align2::RIGHT_CENTER, &figures, mono(10.0), ICE_DIM, 0.0);

        if !resp.hovered() && self.drag.is_none() {
            return None;
        }
        let at = pointer.map(|pos| format!("{} — ", hertz(yf(pos.y)))).unwrap_or_default();
        Some(match hot {
            Some(Drag::Anchor) => "The anchor: the distance is the time at which this frequency arrives. Drag it up or down.".to_string(),
            Some(Drag::Low) => "The low edge of the band the law is spread over; below it everything arrives together. Drag it; double-click for its default.".to_string(),
            Some(Drag::High) => "The high edge of the band the law is spread over; above it everything arrives together. Drag it; double-click for its default.".to_string(),
            Some(Drag::Draw) => format!("{at}draw when each frequency arrives: further right is later."),
            None if path => format!("{at}gold is when each frequency arrives; behind it, what the line is putting out, on the same scale. Choose Drawn to draw over this curve."),
            None => format!("{at}gold is how long each frequency takes round the loop; the ticks on the left are the partials that gives, those on the right plain harmonics."),
        })
    }
}
