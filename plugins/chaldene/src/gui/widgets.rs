//! Controls: ring knobs with a small moon riding the ring, word toggles and word selectors.

use std::f32::consts::{PI, TAU};

use nih_plug::prelude::{Param, ParamSetter};
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, Id, Pos2, Rect, Response, Sense, Shape, Ui};

use super::theme::*;

pub const KNOB_R: f32 = 15.0;
const ARC_START: f32 = 0.75 * PI;
const ARC_SWEEP: f32 = 1.5 * PI;

fn arc_points(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    jupiter_common::gui::arc_points(c, r, a0, a1, 72.0)
}

pub fn arc(p: &egui::Painter, c: Pos2, r: f32, a0: f32, a1: f32, w: f32, col: Color32) {
    p.add(Shape::line(arc_points(c, r, a0, a1), stroke(w, col)));
}

/// Drag, wheel and double-click handling shared by every continuous control. Returns the
/// response; the parameter is updated through the setter.
fn drive<P: Param>(ui: &mut Ui, rect: Rect, setter: &ParamSetter, param: &P, pixels: f32) -> Response {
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

/// A knob in a cell `width` wide whose top-centre is at `top`. `bipolar` draws the value arc
/// from twelve o'clock.
pub fn knob<P: Param>(ui: &mut Ui, setter: &ParamSetter, param: &P, top: Pos2, width: f32, label: &str, accent: Color32, bipolar: bool) -> Response {
    let c = pos2(top.x, top.y + KNOB_R + 4.0);
    let rect = Rect::from_min_size(pos2(top.x - width * 0.5, top.y), vec2(width, KNOB_R * 2.0 + 26.0));
    let resp = drive(ui, rect, setter, param, 170.0);
    let v = param.unmodulated_normalized_value();
    let hot = resp.hovered() || resp.dragged();
    let p = ui.painter();
    let a = ARC_START + ARC_SWEEP * v;
    arc(p, c, KNOB_R, ARC_START, ARC_START + ARC_SWEEP, 1.0, if hot { mix(LINE, TEXT_DIM, 0.45) } else { LINE });
    let from = if bipolar { ARC_START + ARC_SWEEP * 0.5 } else { ARC_START };
    if (a - from).abs() > 0.01 {
        arc(p, c, KNOB_R, from, a, 1.6, alpha(accent, if hot { 1.0 } else { 0.8 }));
    }
    if bipolar {
        p.line_segment([pos2(c.x, c.y - KNOB_R - 3.0), pos2(c.x, c.y - KNOB_R + 2.0)], stroke(1.0, TEXT_FAINT));
    }
    // The moon.
    let m = pos2(c.x + KNOB_R * a.cos(), c.y + KNOB_R * a.sin());
    p.circle_filled(m, 5.5, BG);
    p.circle_filled(m, 3.4, if hot { Color32::WHITE } else { TEXT });
    if hot {
        p.circle_filled(m, 9.0, glow(accent, 0.22));
    }
    // A faint spoke gives the eye the angle even when the arc is short.
    p.line_segment([pos2(c.x + 4.0 * a.cos(), c.y + 4.0 * a.sin()), pos2(c.x + (KNOB_R - 6.5) * a.cos(), c.y + (KNOB_R - 6.5) * a.sin())], stroke(1.0, alpha(TEXT_DIM, if hot { 0.9 } else { 0.45 })));
    let base = pos2(c.x, c.y + KNOB_R + 9.0);
    if hot {
        let s = param.normalized_value_to_string(v, true);
        text(p, base, Align2::CENTER_TOP, s.trim(), body(10.0), TEXT, 0.2);
    } else {
        caps(p, base, Align2::CENTER_TOP, label, 8.5, TEXT_DIM);
    }
    resp
}

/// A word that is lit when on. Returns true when clicked.
pub fn toggle(ui: &mut Ui, id: impl std::hash::Hash, right: Pos2, label: &str, on: bool, accent: Color32) -> (bool, Rect) {
    let font_size = 9.0;
    let w = caps_width(ui.painter(), label, font_size) + 14.0;
    let rect = Rect::from_min_size(pos2(right.x - w, right.y - 8.0), vec2(w, 16.0));
    let resp = ui.interact(rect, Id::new(("toggle", id)), Sense::click());
    let p = ui.painter();
    let col = if on { accent } else if resp.hovered() { TEXT } else { TEXT_DIM };
    let dot = pos2(rect.min.x + 4.0, right.y);
    if on {
        p.circle_filled(dot, 2.6, accent);
        p.circle_filled(dot, 6.0, glow(accent, 0.25));
    } else {
        p.circle_stroke(dot, 2.6, stroke(1.0, col));
    }
    caps(p, pos2(rect.min.x + 12.0, right.y), Align2::LEFT_CENTER, label, font_size, col);
    (resp.clicked(), rect)
}

/// Words side by side, one of them lit. Laid out leftwards from `right`. Returns the index that
/// was clicked, if any, and the area used.
pub fn selector(ui: &mut Ui, id: impl std::hash::Hash + Copy, right: Pos2, options: &[&str], current: usize, accent: Color32) -> (Option<usize>, Rect) {
    let font_size = 9.0;
    let mut x = right.x;
    let mut clicked = None;
    for (i, opt) in options.iter().enumerate().rev() {
        let w = caps_width(ui.painter(), opt, font_size);
        let rect = Rect::from_min_size(pos2(x - w - 4.0, right.y - 8.0), vec2(w + 8.0, 16.0));
        let resp = ui.interact(rect, Id::new(("selector", id, i)), Sense::click());
        let on = i == current;
        let col = if on { accent } else if resp.hovered() { TEXT } else { TEXT_FAINT };
        caps(ui.painter(), pos2(x - w, right.y), Align2::LEFT_CENTER, opt, font_size, col);
        if on {
            ui.painter().line_segment([pos2(x - w, right.y + 8.0), pos2(x - 1.5, right.y + 8.0)], stroke(1.0, alpha(accent, 0.7)));
        }
        if resp.clicked() {
            clicked = Some(i);
        }
        x -= w + 12.0;
    }
    (clicked, Rect::from_min_max(pos2(x + 8.0, right.y - 8.0), pos2(right.x, right.y + 8.0)))
}

/// A section heading: small capitals followed by a hairline that runs up to `line_to`.
pub fn heading(ui: &Ui, left: Pos2, title: &str, line_to: f32) {
    let p = ui.painter();
    let r = text(p, left, Align2::LEFT_CENTER, &title.to_uppercase(), body_medium(9.0), TEXT_DIM, 2.4);
    if line_to > r.max.x + 30.0 {
        p.line_segment([pos2(r.max.x + 10.0, left.y), pos2(line_to, left.y)], stroke(1.0, LINE_SOFT));
    }
}

/// A plain clickable region with hover feedback handled by the caller.
pub use jupiter_common::gui::hit;

/// A short horizontal fader on a hairline track. Double-click for the default.
pub fn fader<P: Param>(ui: &mut Ui, setter: &ParamSetter, param: &P, track: Rect, colour: Color32) -> Response {
    let resp = ui.interact(track, Id::new(("fader", param.name())), Sense::click_and_drag());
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
        setter.begin_set_parameter(param);
        setter.set_parameter_normalized(param, param.default_normalized_value());
        setter.end_set_parameter(param);
    }
    let v = param.unmodulated_normalized_value();
    let hot = resp.hovered() || resp.dragged();
    let y = track.center().y;
    let p = ui.painter();
    p.line_segment([pos2(track.min.x, y), pos2(track.max.x, y)], stroke(1.0, if hot { mix(LINE, TEXT_DIM, 0.5) } else { LINE }));
    p.line_segment([pos2(track.min.x, y), pos2(track.min.x + track.width() * v, y)], stroke(1.5, colour));
    p.circle_filled(pos2(track.min.x + track.width() * v, y), 3.0, if hot { Color32::WHITE } else { TEXT });
    resp
}

/// The orbit's shape as a small drawing of itself: drag it up or down and it changes.
pub fn orbit_shape<P: Param>(ui: &mut Ui, setter: &ParamSetter, param: &P, centre: Pos2, accent: Color32) -> Response {
    let rect = Rect::from_center_size(centre, vec2(30.0, 20.0));
    let resp = drive(ui, rect, setter, param, 110.0);
    let hot = resp.hovered() || resp.dragged();
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    let s = param.unmodulated_normalized_value() * 2.0 - 1.0;
    let (major, minor, lean) = (9.0, 9.0 * (1.0 - s.abs() * 0.85), s * 0.7);
    let pts: Vec<Pos2> = (0..=40)
        .map(|i| {
            let t = i as f32 / 40.0 * TAU;
            let (x, y) = (major * t.cos(), minor * t.sin());
            pos2(centre.x + x * lean.cos() - y * lean.sin(), centre.y + x * lean.sin() + y * lean.cos())
        })
        .collect();
    let p = ui.painter();
    if hot {
        p.rect_filled(rect.expand(1.0), 4.0, alpha(accent, 0.1));
    }
    p.add(Shape::line(pts, stroke(1.4, if hot { accent } else { TEXT_DIM })));
    p.circle_filled(centre, 1.2, if hot { accent } else { TEXT_FAINT });
    resp
}
