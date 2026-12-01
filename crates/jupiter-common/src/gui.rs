//! Small helpers for egui editors that every plugin had its own identical copy of. The look of
//! each plugin (colours, fonts, widgets) stays with the plugin.

use std::f32::consts::TAU;

use nih_plug::prelude::{Param, ParamSetter};
use nih_plug_egui::egui::text::{LayoutJob, TextFormat};
use nih_plug_egui::egui::{self, Align2, Color32, FontId, Id, Painter, Pos2, Rect, Response, Sense, Ui};

/// `c` with its alpha set to `a` (0 to 1).
pub fn alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

/// Linear blend from `a` (t = 0) to `b` (t = 1), opaque.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// Text with letter spacing. Returns the rectangle it covers.
pub fn text(p: &Painter, pos: Pos2, align: Align2, s: &str, font: FontId, color: Color32, spacing: f32) -> Rect {
    let job = LayoutJob::single_section(s.to_owned(), TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() });
    let galley = p.layout_job(job);
    // The spacing after the last letter is not part of the word.
    let size = egui::vec2((galley.size().x - spacing).max(0.0), galley.size().y);
    let rect = align.anchor_size(pos, size);
    p.galley(rect.min, galley, color);
    rect
}

/// A clickable area without any drawing.
pub fn hit(ui: &mut Ui, id: impl std::hash::Hash, rect: Rect) -> Response {
    ui.interact(rect, Id::new(("hit", id)), Sense::click())
}

/// Points along a circular arc from angle `a0` to `a1`, about `per_turn` of them per full circle.
pub fn arc_points(c: Pos2, r: f32, a0: f32, a1: f32, per_turn: f32) -> Vec<Pos2> {
    let steps = (((a1 - a0).abs() / TAU) * per_turn).ceil().max(2.0) as usize;
    (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / steps as f32;
            egui::pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect()
}

/// Sets a parameter as one complete gesture (begin, set, end), for clicks and other one-shot
/// changes.
pub fn set_param<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

/// [`set_param`] with a normalized value.
pub fn set_param_normalized<P: Param>(setter: &ParamSetter, param: &P, value: f32) {
    setter.begin_set_parameter(param);
    setter.set_parameter_normalized(param, value);
    setter.end_set_parameter(param);
}
