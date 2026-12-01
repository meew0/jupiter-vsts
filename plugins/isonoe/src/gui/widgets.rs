//! Controls, drawn as on an engraved instrument: dials with a graduated rim, words that are
//! printed in reverse when chosen, and small boxes to tick.

use std::f32::consts::PI;

use nih_plug::prelude::{Param, ParamSetter};
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, Id, Pos2, Rect, Response, Sense, Shape, StrokeKind, Ui};

use super::theme::*;

const ARC_START: f32 = 0.75 * PI;
const ARC_SWEEP: f32 = 1.5 * PI;

pub fn arc(p: &egui::Painter, c: Pos2, r: f32, a0: f32, a1: f32, w: f32, col: Color32) {
    p.add(Shape::line(jupiter_common::gui::arc_points(c, r, a0, a1, 96.0), stroke(w, col)));
}

pub use jupiter_common::gui::set_param as set;

/// Drag, wheel and double-click handling shared by every continuous control.
pub fn drive<P: Param>(ui: &mut Ui, rect: Rect, setter: &ParamSetter, param: &P, pixels: f32) -> Response {
    let id = Id::new(("knob", param.name()));
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    if resp.drag_started() {
        setter.begin_set_parameter(param);
        ui.data_mut(|d| d.insert_temp(id, param.unmodulated_normalized_value()));
    }
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let delta = -resp.drag_delta().y / pixels * if fine { 0.1 } else { 1.0 };
        // The running value is kept apart from the parameter so stepped ones do not stick.
        let v = (ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) + delta).clamp(0.0, 1.0);
        ui.data_mut(|d| d.insert_temp(id, v));
        setter.set_parameter_normalized(param, v);
    }
    if resp.drag_stopped() {
        setter.end_set_parameter(param);
    }
    if resp.double_clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter_normalized(param, param.default_normalized_value());
        setter.end_set_parameter(param);
    }
    if resp.hovered() && !resp.dragged() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            let fine = ui.input(|i| i.modifiers.shift);
            let step = param.step_count().map(|s| 1.0 / s as f32).unwrap_or(if fine { 0.002 } else { 0.012 });
            let acc_id = id.with("wheel");
            let mut acc = ui.data(|d| d.get_temp::<f32>(acc_id)).unwrap_or(0.0) + scroll / 30.0;
            if acc.abs() >= 1.0 {
                let v = (param.unmodulated_normalized_value() + acc.trunc() * step).clamp(0.0, 1.0);
                setter.begin_set_parameter(param);
                setter.set_parameter_normalized(param, v);
                setter.end_set_parameter(param);
                acc -= acc.trunc();
            }
            ui.data_mut(|d| d.insert_temp(acc_id, acc));
        }
    }
    resp
}

/// A dial: a graduated rim, the set part of it inked in red, and a hand.
#[allow(clippy::too_many_arguments)]
fn dial(p: &egui::Painter, c: Pos2, r: f32, v: f32, ticks: usize, bipolar: bool, hot: bool, live: bool) {
    let a = ARC_START + ARC_SWEEP * v;
    let big = r > 20.0;
    // The face.
    p.circle_filled(c, r - 4.5, if hot { PAPER_LIGHT } else { mix(PAPER, PAPER_LIGHT, 0.55) });
    p.circle_stroke(c, r - 4.5, stroke(1.0, if live { INK } else { INK_FAINT }));
    // The graduation.
    for i in 0..=ticks {
        let t = ARC_START + ARC_SWEEP * i as f32 / ticks as f32;
        let long = i % (ticks / 2).max(1) == 0;
        let (s, co) = t.sin_cos();
        let (r0, r1) = (r + 1.0, r + if long { 4.0 } else { 2.5 });
        p.line_segment([pos2(c.x + r0 * co, c.y + r0 * s), pos2(c.x + r1 * co, c.y + r1 * s)], stroke(1.0, if !live { RULE } else if long { INK_SOFT } else { INK_FAINT }));
    }
    let from = if bipolar { ARC_START + ARC_SWEEP * 0.5 } else { ARC_START };
    if (a - from).abs() > 0.01 {
        arc(p, c, r - 2.0, from, a, if big { 3.0 } else { 2.2 }, if live { RED } else { INK_FAINT });
    }
    // The hand.
    let (s, co) = a.sin_cos();
    let inner = if big { 0.5 } else { 0.0 };
    p.line_segment([pos2(c.x + (r - 5.5) * co, c.y + (r - 5.5) * s), pos2(c.x + r * inner * co, c.y + r * inner * s)], stroke(if big { 1.8 } else { 1.5 }, if live { INK } else { INK_FAINT }));
    if !big {
        p.circle_filled(c, 1.6, if live { INK } else { INK_FAINT });
    }
}

/// A small dial in a cell `width` wide whose top-centre is at `top`. `live` is false when the
/// control has no effect right now; it still works, but is drawn faintly.
#[allow(clippy::too_many_arguments)]
pub fn knob<P: Param>(ui: &mut Ui, setter: &ParamSetter, param: &P, top: Pos2, width: f32, name: &str, bipolar: bool, live: bool) -> Response {
    let r = 15.0;
    let c = pos2(top.x, top.y + r + 5.0);
    let rect = Rect::from_min_size(pos2(top.x - width * 0.5, top.y), vec2(width, r * 2.0 + 28.0));
    let resp = drive(ui, rect, setter, param, 170.0);
    let v = param.unmodulated_normalized_value();
    let hot = resp.hovered() || resp.dragged();
    let p = ui.painter();
    dial(p, c, r, v, 10, bipolar, hot, live);
    let base = pos2(c.x, c.y + r + 5.0);
    if hot {
        let s = param.normalized_value_to_string(v, true);
        text(p, base, Align2::CENTER_TOP, s.trim(), medium(12.0), INK, 0.0);
    } else {
        caps(p, base, Align2::CENTER_TOP, name, 11.5, if live { INK_SOFT } else { INK_FAINT });
    }
    resp
}

/// A large dial centred on `c`, with its value written on its face.
pub fn big_knob<P: Param>(ui: &mut Ui, setter: &ParamSetter, param: &P, c: Pos2, name: &str) -> Response {
    let r = 32.0;
    let rect = Rect::from_center_size(pos2(c.x, c.y + 8.0), vec2(r * 2.0 + 14.0, r * 2.0 + 36.0));
    let resp = drive(ui, rect, setter, param, 220.0);
    let v = param.unmodulated_normalized_value();
    let hot = resp.hovered() || resp.dragged();
    let p = ui.painter();
    dial(p, c, r, v, 20, false, hot, true);
    let s = param.normalized_value_to_string(v, true);
    let s = s.trim();
    // The figure large, its unit small beside it.
    let (figure, unit) = s.split_once(' ').unwrap_or((s, ""));
    let fr = text(p, pos2(c.x - if unit.is_empty() { 0.0 } else { 5.0 }, c.y), Align2::CENTER_CENTER, figure, medium(17.0), INK, 0.0);
    if !unit.is_empty() {
        text(p, pos2(fr.max.x + 2.0, c.y + 2.0), Align2::LEFT_CENTER, unit, body(11.0), INK_SOFT, 0.0);
    }
    caps(p, pos2(c.x, c.y + r + 9.0), Align2::CENTER_TOP, name, 13.0, INK);
    resp
}

/// Words side by side; the chosen one is printed in reverse. Laid out rightwards from `left`.
/// Returns the index that was clicked, if any, the index under the pointer, if any, and the
/// area used.
pub fn selector(ui: &mut Ui, id: impl std::hash::Hash + Copy, left: Pos2, options: &[&str], current: usize, size: f32, live: bool) -> (Option<usize>, Option<usize>, Rect) {
    let mut x = left.x;
    let (mut clicked, mut hovered) = (None, None);
    for (i, opt) in options.iter().enumerate() {
        let w = caps_width(ui.painter(), opt, size);
        let rect = Rect::from_min_size(pos2(x - 6.0, left.y - 10.0), vec2(w + 12.0, 20.0));
        let resp = ui.interact(rect, Id::new(("selector", id, i)), Sense::click());
        let on = i == current;
        let p = ui.painter();
        let col = if on {
            p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 2.0, if live { INK } else { INK_FAINT });
            PAPER_LIGHT
        } else if resp.hovered() {
            p.line_segment([pos2(x, left.y + 8.0), pos2(x + w, left.y + 8.0)], stroke(1.0, INK));
            INK
        } else {
            INK_SOFT
        };
        caps(p, pos2(x, left.y - 1.0), Align2::LEFT_CENTER, opt, size, col);
        if resp.clicked() {
            clicked = Some(i);
        }
        if resp.hovered() {
            hovered = Some(i);
        }
        x += w + 15.0;
    }
    (clicked, hovered, Rect::from_min_max(pos2(left.x - 6.0, left.y - 10.0), pos2(x - 9.0, left.y + 10.0)))
}

/// A box to tick, with its name beside it.
pub fn switch(ui: &mut Ui, id: impl std::hash::Hash, left: Pos2, name: &str, on: bool) -> Response {
    let size = 11.5;
    let w = caps_width(ui.painter(), name, size) + 18.0;
    let rect = Rect::from_min_size(pos2(left.x - 3.0, left.y - 9.0), vec2(w + 3.0, 18.0));
    let resp = ui.interact(rect, Id::new(("switch", id)), Sense::click());
    let p = ui.painter();
    let b = Rect::from_center_size(pos2(left.x + 5.0, left.y), vec2(10.0, 10.0));
    p.rect(b, 1.0, if on { RED } else { PAPER_LIGHT }, stroke(1.0, if on { RED } else if resp.hovered() { INK } else { INK_SOFT }), StrokeKind::Inside);
    caps(p, pos2(left.x + 15.0, left.y + 0.5), Align2::LEFT_CENTER, name, size, if on || resp.hovered() { INK } else { INK_SOFT });
    resp
}

/// A section heading: a red lozenge, small capitals, and a hairline running up to `line_to`.
pub fn heading(ui: &Ui, left: Pos2, title: &str, line_to: f32) -> Rect {
    let p = ui.painter();
    let c = pos2(left.x + 3.0, left.y);
    p.add(Shape::convex_polygon(vec![pos2(c.x, c.y - 3.5), pos2(c.x + 3.5, c.y), pos2(c.x, c.y + 3.5), pos2(c.x - 3.5, c.y)], RED, egui::Stroke::NONE));
    let r = text(p, pos2(left.x + 12.0, left.y - 1.0), Align2::LEFT_CENTER, &title.to_lowercase(), small_caps(12.5), INK, 2.2);
    if line_to > r.max.x + 14.0 {
        p.line_segment([pos2(r.max.x + 10.0, left.y), pos2(line_to, left.y)], stroke(1.0, RULE));
    }
    r
}

/// A plain clickable region; feedback is up to the caller.
pub use jupiter_common::gui::hit;

/// A small arrow button pointing left or right.
pub fn arrow(ui: &mut Ui, id: impl std::hash::Hash, c: Pos2, right: bool) -> Response {
    let resp = ui.interact(Rect::from_center_size(c, vec2(22.0, 24.0)), Id::new(("arrow", id)), Sense::click());
    let d = if right { 1.0 } else { -1.0 };
    let col = if resp.hovered() { RED } else { INK };
    let pts = vec![pos2(c.x - 3.0 * d, c.y - 5.0), pos2(c.x + 3.5 * d, c.y), pos2(c.x - 3.0 * d, c.y + 5.0)];
    ui.painter().add(Shape::convex_polygon(pts, col, egui::Stroke::NONE));
    resp
}
