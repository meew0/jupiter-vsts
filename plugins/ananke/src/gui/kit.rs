//! The controls: dials that stand out of the ground with a gold arc for what is set, rows of
//! choices sunk into it, small switches, and steppers for lists.

use std::f32::consts::PI;

use nih_plug::prelude::{Param, ParamSetter};
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, Id, Pos2, Rect, Response, Sense, Shape, StrokeKind, Ui};

use super::theme::*;

pub use jupiter_common::gui::{hit, set_param as set};

const ARC_START: f32 = 0.75 * PI;
const ARC_SWEEP: f32 = 1.5 * PI;

pub fn arc(p: &egui::Painter, c: Pos2, r: f32, a0: f32, a1: f32, w: f32, col: Color32) {
    p.add(Shape::line(jupiter_common::gui::arc_points(c, r, a0, a1, 120.0), stroke(w, col)));
}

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

/// The face of a dial of radius `r`: a track with the set part in gold, and a cap that stands
/// out of the panel with a pointer on it.
fn dial(p: &egui::Painter, c: Pos2, r: f32, v: f32, bipolar: bool, hot: bool, live: bool) {
    let a = ARC_START + ARC_SWEEP * v;
    let big = r > 24.0;
    let track = r + if big { 8.0 } else { 6.0 };
    let width = if big { 3.0 } else { 2.2 };
    if live {
        arc(p, c, track, ARC_START, ARC_START + ARC_SWEEP, width, alpha(Color32::BLACK, 0.3));
        arc(p, c, track, ARC_START, ARC_START + ARC_SWEEP, width - 1.0, alpha(ICE, 0.16));
        let from = if bipolar { ARC_START + ARC_SWEEP * 0.5 } else { ARC_START };
        let gold = if hot { GOLD_HOT } else { GOLD };
        if (a - from).abs() > 0.012 {
            arc(p, c, track, from.min(a), from.max(a), width, gold);
        }
        if bipolar {
            let (s, co) = (ARC_START + ARC_SWEEP * 0.5).sin_cos();
            p.line_segment([pos2(c.x + (track - 3.0) * co, c.y + (track - 3.0) * s), pos2(c.x + (track + 3.0) * co, c.y + (track + 3.0) * s)], stroke(1.2, ICE_DIM));
        }
        // The end of the arc glows a little.
        let (s, co) = a.sin_cos();
        let end = pos2(c.x + track * co, c.y + track * s);
        glow(p, end, if big { 9.0 } else { 7.0 }, alpha(GOLD, if hot { 0.55 } else { 0.32 }));
        p.circle_filled(end, width * 0.5 + 1.0, GOLD_HOT);
    } else {
        // Out of use: a dashed ring and nothing set.
        let dashes = 22;
        for i in 0..dashes {
            let a0 = ARC_START + ARC_SWEEP * (i as f32 + 0.2) / dashes as f32;
            let a1 = ARC_START + ARC_SWEEP * (i as f32 + 0.65) / dashes as f32;
            arc(p, c, track, a0, a1, 1.2, alpha(ICE, 0.2));
        }
    }
    // The cap and its shadow.
    for (grow, drop, strength) in [(5.0, 4.0, 0.1), (2.5, 2.5, 0.16), (0.5, 1.5, 0.26)] {
        p.circle_filled(pos2(c.x, c.y + drop), r + grow, alpha(Color32::BLACK, strength));
    }
    let (top, bottom) = if !live {
        (mix(RAISED_BOTTOM, GROUND_TOP, 0.7), mix(RAISED_BOTTOM, GROUND_BOTTOM, 0.7))
    } else if hot {
        (mix(RAISED_TOP, ICE, 0.14), mix(RAISED_BOTTOM, RAISED_TOP, 0.3))
    } else {
        (RAISED_TOP, RAISED_BOTTOM)
    };
    disc(p, c, r, top, bottom);
    p.circle_stroke(c, r - 0.5, stroke(1.0, alpha(Color32::BLACK, 0.28)));
    // Light on the upper rim.
    arc(p, c, r - 1.5, 1.12 * PI, 1.88 * PI, 1.0, alpha(ICE, if live { 0.5 } else { 0.2 }));
    // The pointer.
    let (s, co) = a.sin_cos();
    let (r0, r1) = (r * if big { 0.5 } else { 0.38 }, r - if big { 6.0 } else { 4.5 });
    let ink = if live { ICE } else { ICE_DIM };
    p.line_segment([pos2(c.x + r0 * co, c.y + r0 * s), pos2(c.x + r1 * co, c.y + r1 * s)], stroke(if big { 2.4 } else { 2.0 }, ink));
    p.circle_filled(pos2(c.x + r1 * co, c.y + r1 * s), if big { 1.2 } else { 1.0 }, ink);
}

/// A small dial in a cell `width` wide whose top-centre is at `top`, with its name and its
/// value under it. `live` is false when the control has no effect right now; it still works,
/// but is drawn out of use.
pub fn knob<P: Param>(ui: &mut Ui, setter: &ParamSetter, param: &P, top: Pos2, width: f32, name: &str, value: Option<&str>, bipolar: bool, live: bool) -> Response {
    let r = 16.0;
    let c = pos2(top.x, top.y + r + 9.0);
    let rect = Rect::from_min_size(pos2(top.x - width * 0.5, top.y), vec2(width, r * 2.0 + 50.0));
    let resp = drive(ui, rect, setter, param, 170.0);
    let v = param.unmodulated_normalized_value();
    let hot = resp.hovered() || resp.dragged();
    let p = ui.painter();
    dial(p, c, r, v, bipolar, hot, live);
    let own = param.normalized_value_to_string(v, true);
    let shown = value.unwrap_or(own.trim());
    caps(p, pos2(c.x, c.y + r + 15.0), Align2::CENTER_CENTER, name, 9.5, if !live { ICE_DIM } else if hot { ICE } else { ICE_SOFT });
    text(p, pos2(c.x, c.y + r + 30.0), Align2::CENTER_CENTER, shown, mono(11.0), if !live { alpha(ICE_DIM, 0.7) } else if hot { GOLD_HOT } else { ICE }, 0.0);
    resp
}

/// A large dial centred on `c`, with its value, large, under it.
pub fn big_knob<P: Param>(ui: &mut Ui, setter: &ParamSetter, param: &P, c: Pos2) -> Response {
    let r = 34.0;
    let rect = Rect::from_min_max(pos2(c.x - r - 14.0, c.y - r - 14.0), pos2(c.x + r + 14.0, c.y + r + 44.0));
    let resp = drive(ui, rect, setter, param, 240.0);
    let v = param.unmodulated_normalized_value();
    let hot = resp.hovered() || resp.dragged();
    let p = ui.painter();
    dial(p, c, r, v, false, hot, true);
    let own = param.normalized_value_to_string(v, true);
    let shown = own.trim();
    // The figure large, its unit small beside it.
    let (figure, unit) = shown.split_once(' ').unwrap_or((shown, ""));
    let fw = width_of(p, figure, mono(17.0));
    let uw = if unit.is_empty() { 0.0 } else { width_of(p, unit, mono(11.0)) + 4.0 };
    let x = c.x - 0.5 * (fw + uw);
    text(p, pos2(x, c.y + r + 27.0), Align2::LEFT_CENTER, figure, mono(17.0), if hot { GOLD_HOT } else { ICE }, 0.0);
    if !unit.is_empty() {
        text(p, pos2(x + fw + 4.0, c.y + r + 29.0), Align2::LEFT_CENTER, unit, mono(11.0), ICE_SOFT, 0.0);
    }
    resp
}

/// A row of choices in a sunken slot; the chosen one is a pale key with dark lettering.
/// Returns the index that was clicked, if any, and the index under the pointer, if any.
pub fn segmented(ui: &mut Ui, id: impl std::hash::Hash + Copy, rect: Rect, options: &[&str], current: usize, live: bool) -> (Option<usize>, Option<usize>) {
    let p = ui.painter().clone();
    let radius = rect.height() * 0.5;
    p.rect_stroke(rect.translate(vec2(0.0, 1.0)), CornerRadius::same(radius as u8), stroke(1.0, alpha(ICE, 0.14)), StrokeKind::Outside);
    p.rect_filled(rect, radius, alpha(rgb(4, 8, 56), 0.72));
    let w = rect.width() / options.len() as f32;
    let (mut clicked, mut hovered) = (None, None);
    for (i, option) in options.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(rect.left() + i as f32 * w, rect.top()), vec2(w, rect.height()));
        let resp = ui.interact(cell, Id::new(("segment", id, i)), Sense::click());
        let on = i == current;
        let colour = if on {
            let key = cell.shrink(2.0).translate(vec2(0.0, 0.5));
            p.rect_filled(key.translate(vec2(0.0, 1.0)), radius, alpha(Color32::BLACK, 0.3));
            gradient(&p, key, radius - 2.0, if live { ICE } else { ICE_DIM }, if live { mix(ICE, ICE_SOFT, 0.55) } else { mix(ICE_DIM, GROUND_BOTTOM, 0.3) });
            INK
        } else if resp.hovered() {
            p.rect_filled(cell.shrink(2.0), radius, alpha(ICE, 0.09));
            ICE
        } else if live {
            ICE_SOFT
        } else {
            ICE_DIM
        };
        caps(&p, pos2(cell.center().x, cell.center().y), Align2::CENTER_CENTER, option, 9.5, colour);
        if resp.clicked() {
            clicked = Some(i);
        }
        if resp.hovered() {
            hovered = Some(i);
        }
    }
    (clicked, hovered)
}

/// A small switch with its name beside it. `left` is the centre of its left edge.
pub fn toggle(ui: &mut Ui, id: impl std::hash::Hash, left: Pos2, name: &str, on: bool, live: bool) -> Response {
    let (w, h) = (26.0, 14.0);
    let label = caps_width(ui.painter(), name, 9.5);
    let rect = Rect::from_min_size(pos2(left.x - 2.0, left.y - 11.0), vec2(w + 10.0 + label + 4.0, 22.0));
    let resp = ui.interact(rect, Id::new(("toggle", id)), Sense::click());
    let p = ui.painter();
    let slot = Rect::from_min_size(pos2(left.x, left.y - h * 0.5), vec2(w, h));
    p.rect_stroke(slot.translate(vec2(0.0, 1.0)), CornerRadius::same(7), stroke(1.0, alpha(ICE, 0.14)), StrokeKind::Outside);
    p.rect_filled(slot, 7.0, if on && live { mix(GOLD, rgb(120, 80, 10), 0.25) } else { alpha(rgb(4, 8, 56), 0.75) });
    let x = if on { slot.right() - h * 0.5 } else { slot.left() + h * 0.5 };
    let c = pos2(x, slot.center().y + 0.5);
    if on && live {
        glow(p, c, 13.0, alpha(GOLD_HOT, 0.4));
    }
    p.circle_filled(pos2(c.x, c.y + 1.0), 5.0, alpha(Color32::BLACK, 0.35));
    let lit = on && live;
    disc(p, c, 5.0, if lit { Color32::WHITE } else if resp.hovered() { ICE } else { ICE_SOFT }, if lit { GOLD_HOT } else { ICE_DIM });
    caps(p, pos2(slot.right() + 9.0, left.y), Align2::LEFT_CENTER, name, 9.5, if !live { ICE_DIM } else if on || resp.hovered() { ICE } else { ICE_SOFT });
    resp
}

/// A value with an arrow on either side. Returns -1 or 1 when an arrow is clicked (or the
/// wheel is turned over it), and the response of the whole.
pub fn stepper(ui: &mut Ui, id: impl std::hash::Hash + Copy, rect: Rect, value: &str, live: bool) -> (i32, Response) {
    let whole = ui.interact(rect, Id::new(("stepper", id)), Sense::hover());
    let p = ui.painter().clone();
    let radius = rect.height() * 0.5;
    p.rect_stroke(rect.translate(vec2(0.0, 1.0)), CornerRadius::same(radius as u8), stroke(1.0, alpha(ICE, 0.14)), StrokeKind::Outside);
    p.rect_filled(rect, radius, alpha(rgb(4, 8, 56), 0.72));
    let mut delta = 0;
    for (right, x) in [(false, rect.left() + 13.0), (true, rect.right() - 13.0)] {
        let c = pos2(x, rect.center().y);
        let resp = ui.interact(Rect::from_center_size(c, vec2(24.0, rect.height())), Id::new(("stepper-arrow", id, right)), Sense::click());
        let d = if right { 1.0 } else { -1.0 };
        let colour = if resp.hovered() { GOLD_HOT } else if live { ICE_SOFT } else { ICE_DIM };
        p.add(Shape::convex_polygon(vec![pos2(c.x - 2.5 * d, c.y - 4.0), pos2(c.x + 3.0 * d, c.y), pos2(c.x - 2.5 * d, c.y + 4.0)], colour, egui::Stroke::NONE));
        if resp.clicked() {
            delta = d as i32;
        }
    }
    if whole.hovered() || ui.rect_contains_pointer(rect) {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        let acc_id = Id::new(("stepper-wheel", id));
        let mut acc = ui.data(|d| d.get_temp::<f32>(acc_id)).unwrap_or(0.0) + scroll / 40.0;
        if acc.abs() >= 1.0 {
            delta = acc.signum() as i32;
            acc = 0.0;
        }
        ui.data_mut(|d| d.insert_temp(acc_id, acc));
    }
    line_centred(&p, rect.center(), value, body(12.0), if live { ICE } else { ICE_DIM }, rect.width() - 48.0);
    (delta, whole)
}

fn line_centred(p: &egui::Painter, c: Pos2, s: &str, font: egui::FontId, color: Color32, width: f32) {
    let size = if width_of(p, s, font.clone()) > width { font.size - 1.5 } else { font.size };
    text(p, c, Align2::CENTER_CENTER, s, egui::FontId::new(size, font.family), color, 0.0);
}

/// A panel's title: a gold tick, capitals, and a hairline running up to `line_to`.
pub fn heading(p: &egui::Painter, left: Pos2, title: &str, line_to: f32) {
    p.rect_filled(Rect::from_min_size(pos2(left.x, left.y - 5.0), vec2(2.0, 10.0)), 1.0, GOLD);
    let r = text(p, pos2(left.x + 9.0, left.y), Align2::LEFT_CENTER, &title.to_uppercase(), semibold(10.5), ICE, 2.0);
    if line_to > r.max.x + 14.0 {
        p.line_segment([pos2(r.max.x + 10.0, left.y), pos2(line_to, left.y)], stroke(1.0, alpha(ICE, 0.14)));
    }
}

/// A small caption over a control.
pub fn caption(p: &egui::Painter, pos: Pos2, s: &str, live: bool) {
    caps(p, pos, Align2::LEFT_CENTER, s, 8.5, if live { ICE_DIM } else { alpha(ICE_DIM, 0.6) });
}

/// A key that stands out of the panel and does something when pressed. `lit` rings it in gold.
pub fn button(ui: &mut Ui, id: impl std::hash::Hash, rect: Rect, name: &str, lit: bool) -> Response {
    let resp = ui.interact(rect, Id::new(("button", id)), Sense::click());
    let p = ui.painter();
    let down = resp.is_pointer_button_down_on();
    let radius = rect.height() * 0.5;
    let face = if down { rect.translate(vec2(0.0, 1.0)) } else { rect };
    if !down {
        p.rect_filled(rect.translate(vec2(0.0, 2.0)), radius, alpha(Color32::BLACK, 0.3));
    }
    if lit {
        glow(p, rect.center(), rect.width() * 0.75, alpha(GOLD, 0.35));
    }
    let (top, bottom) = if down { (RAISED_BOTTOM, RAISED_BOTTOM) } else if resp.hovered() { (mix(RAISED_TOP, ICE, 0.14), mix(RAISED_BOTTOM, RAISED_TOP, 0.3)) } else { (RAISED_TOP, RAISED_BOTTOM) };
    gradient(p, face, radius, top, bottom);
    p.rect_stroke(face, CornerRadius::same(radius as u8), stroke(1.0, if lit { GOLD_HOT } else { alpha(ICE, 0.32) }), StrokeKind::Inside);
    caps(p, face.center(), Align2::CENTER_CENTER, name, 9.5, if lit { GOLD_HOT } else { ICE });
    resp
}

/// A small arrow button pointing left or right.
pub fn arrow(ui: &mut Ui, id: impl std::hash::Hash, c: Pos2, right: bool) -> Response {
    let resp = ui.interact(Rect::from_center_size(c, vec2(24.0, 26.0)), Id::new(("arrow", id)), Sense::click());
    let d = if right { 1.0 } else { -1.0 };
    let colour = if resp.hovered() { GOLD_HOT } else { ICE_SOFT };
    ui.painter().add(Shape::convex_polygon(vec![pos2(c.x - 3.0 * d, c.y - 5.0), pos2(c.x + 3.5 * d, c.y), pos2(c.x - 3.0 * d, c.y + 5.0)], colour, egui::Stroke::NONE));
    resp
}
