//! Theme and small custom-painted controls.

use nih_plug_egui::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Id, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};

use crate::model::Category;

// The faceplate and what is printed on it.
pub const PLATE: Color32 = Color32::from_rgb(213, 207, 193);
pub const PLATE_HI: Color32 = Color32::from_rgb(237, 232, 220);
pub const PLATE_LO: Color32 = Color32::from_rgb(176, 169, 153);
pub const INK: Color32 = Color32::from_rgb(40, 37, 33);
pub const INK_DIM: Color32 = Color32::from_rgb(110, 103, 91);
// Dark parts: wells, keys, knob caps, and the screen.
pub const WELL: Color32 = Color32::from_rgb(27, 26, 25);
pub const WELL_HI: Color32 = Color32::from_rgb(50, 48, 45);
pub const KEY: Color32 = Color32::from_rgb(64, 61, 57);
pub const SCREEN: Color32 = Color32::from_rgb(15, 18, 16);
pub const SCREEN_LINE: Color32 = Color32::from_rgb(52, 58, 56);
/// Text on dark surfaces.
pub const TEXT: Color32 = Color32::from_rgb(234, 228, 214);
pub const TEXT_DIM: Color32 = Color32::from_rgb(142, 137, 126);
/// The display colour.
pub const AMBER: Color32 = Color32::from_rgb(255, 180, 70);
pub const ACCENT: Color32 = Color32::from_rgb(232, 92, 38);
pub const GOOD: Color32 = Color32::from_rgb(64, 178, 104);
pub const WARN: Color32 = Color32::from_rgb(240, 160, 30);
pub const BAD: Color32 = Color32::from_rgb(218, 62, 52);

pub fn cat_color(c: Category) -> Color32 {
    match c {
        Category::Kick => Color32::from_rgb(255, 90, 110),
        Category::Snare => Color32::from_rgb(74, 168, 255),
        Category::Clap => Color32::from_rgb(255, 154, 74),
        Category::ClosedHat => Color32::from_rgb(255, 216, 74),
        Category::OpenHat => Color32::from_rgb(123, 224, 106),
        Category::Cymbal => Color32::from_rgb(74, 224, 208),
        Category::Tom => Color32::from_rgb(185, 138, 255),
        Category::Perc => Color32::from_rgb(255, 122, 208),
        Category::Fx => Color32::from_rgb(154, 166, 184),
    }
}

pub fn dim(c: Color32, f: f32) -> Color32 {
    Color32::from_rgb((c.r() as f32 * f) as u8, (c.g() as f32 * f) as u8, (c.b() as f32 * f) as u8)
}

pub use jupiter_common::gui::{alpha, mix};

pub const TEXT_SCALE: f32 = 1.2;

pub fn font(size: f32) -> FontId {
    // Every size in the editor goes through here, so this is the global text scale.
    FontId::proportional(size * TEXT_SCALE)
}

/// The display typeface, for readouts.
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size * TEXT_SCALE)
}

/// Ink or paper, whichever reads on `c`.
pub fn on_color(c: Color32) -> Color32 {
    let l = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if l > 135.0 {
        INK
    } else {
        Color32::from_rgb(250, 246, 238)
    }
}

/// A hole in the faceplate: displays, fader slots, key beds.
pub fn well(p: &egui::Painter, rect: Rect, r: f32, fill: Color32) {
    // The plate's edge catches light below the hole and is in shadow above it.
    p.rect_filled(rect.expand(1.0).translate(vec2(0.0, 1.0)), r + 1.0, PLATE_HI);
    p.rect_filled(rect.expand(1.0).translate(vec2(0.0, -0.5)), r + 1.0, PLATE_LO);
    p.rect_filled(rect, r, fill);
    p.line_segment(
        [rect.left_top() + vec2(r, 1.0), rect.right_top() + vec2(-r, 1.0)],
        stroke(2.0, alpha(Color32::BLACK, 0.35)),
    );
}

/// A raised cap. `down` draws it pressed in; returns the rect its face ends up at.
pub fn cap(p: &egui::Painter, rect: Rect, r: f32, fill: Color32, down: bool) -> Rect {
    let face = if down { rect.translate(vec2(0.0, 1.0)) } else { rect };
    if !down {
        p.rect_filled(rect.translate(vec2(0.0, 2.0)), r, alpha(Color32::BLACK, 0.30));
    }
    p.rect_filled(face, r, fill);
    p.rect_stroke(face, r, stroke(1.0, alpha(Color32::BLACK, if down { 0.45 } else { 0.28 })), StrokeKind::Inside);
    p.line_segment(
        [face.left_top() + vec2(r, 1.5), face.right_top() + vec2(-r, 1.5)],
        stroke(1.0, alpha(Color32::WHITE, if down { 0.10 } else { 0.38 })),
    );
    face
}

/// An indicator light; `on` runs from 0 (dark lens) to 1.
pub fn led(p: &egui::Painter, c: Pos2, r: f32, color: Color32, on: f32) {
    let on = on.clamp(0.0, 1.0);
    p.circle_filled(c, r + 1.5, WELL);
    if on > 0.05 {
        p.circle_filled(c, r + 3.5, alpha(color, 0.22 * on));
    }
    p.circle_filled(c, r, mix(dim(color, 0.30), mix(color, Color32::WHITE, 0.15), on));
    p.circle_filled(c + vec2(-r * 0.3, -r * 0.35), r * 0.28, alpha(Color32::WHITE, 0.25 + 0.3 * on));
}

/// A slotted screw head, for the corners of the faceplate.
pub fn screw(p: &egui::Painter, c: Pos2, turn: f32) {
    p.circle_filled(c + vec2(0.0, 1.0), 5.0, PLATE_HI);
    p.circle_filled(c, 5.0, PLATE_LO);
    p.circle_stroke(c, 5.0, stroke(1.0, alpha(Color32::BLACK, 0.30)));
    let d = vec2(turn.cos(), turn.sin()) * 3.6;
    p.line_segment([c - d, c + d], stroke(1.4, alpha(Color32::BLACK, 0.45)));
}

/// Small capitals printed on the faceplate.
pub fn legend(p: &egui::Painter, pos: Pos2, align: Align2, s: &str) {
    p.text(pos, align, s, font(8.5), INK_DIM);
}

/// A printed outline around a group of controls, with its name set into the top edge.
pub fn group(p: &egui::Painter, rect: Rect, title: &str) {
    p.rect_stroke(rect, 5.0, stroke(1.0, alpha(INK_DIM, 0.45)), StrokeKind::Inside);
    if !title.is_empty() {
        let g = p.layout_no_wrap(title.to_string(), font(8.5), INK_DIM);
        let at = pos2(rect.left() + 12.0, rect.top() - g.size().y * 0.5);
        p.rect_filled(Rect::from_min_size(at - vec2(4.0, 0.0), g.size() + vec2(8.0, 0.0)), 0.0, PLATE);
        p.galley(at, g, INK_DIM);
    }
}

/// Remembers the help text of whatever is hovered; shown in the status bar.
pub fn help(ui: &Ui, resp: &Response, text: &str) {
    if resp.hovered() || resp.dragged() {
        ui.ctx().data_mut(|d| d.insert_temp(Id::new("taygete-help"), text.to_string()));
    }
}

pub fn take_help(ctx: &egui::Context) -> String {
    ctx.data_mut(|d| d.remove_temp::<String>(Id::new("taygete-help"))).unwrap_or_default()
}

pub fn text(ui: &Ui, pos: Pos2, align: Align2, s: impl ToString, size: f32, color: Color32) -> Rect {
    ui.painter().text(pos, align, s, font(size), color)
}

/// Text clipped to a rectangle (left-aligned, vertically centred).
pub fn text_clipped(ui: &Ui, rect: Rect, s: &str, size: f32, color: Color32) {
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).text(
        pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        s,
        font(size),
        color,
    );
}

fn drag_value(ui: &Ui, resp: &Response, value: &mut f32, min: f32, max: f32, default: f32, pixels: f32) -> bool {
    let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.command || i.modifiers.alt));
    let mut changed = false;
    if resp.double_clicked() || (resp.clicked() && ctrl) {
        *value = default;
        changed = true;
    } else if resp.dragged() {
        let d = resp.drag_delta();
        let delta = (d.x - d.y) / pixels * (max - min) * if shift { 0.1 } else { 1.0 };
        if delta != 0.0 {
            *value = (*value + delta).clamp(min, max);
            changed = true;
        }
    }
    changed | wheel_value(ui, resp, value, min, max)
}

/// Mouse wheel over a control: 2% of its range per notch, 0.2% with Shift.
fn wheel_value(ui: &Ui, resp: &Response, value: &mut f32, min: f32, max: f32) -> bool {
    if !resp.hovered() {
        return false;
    }
    let (scroll, shift) = ui.input(|i| (i.smooth_scroll_delta.y + i.smooth_scroll_delta.x, i.modifiers.shift));
    if scroll == 0.0 {
        return false;
    }
    let before = *value;
    *value = (*value + scroll / 50.0 * (max - min) * if shift { 0.002 } else { 0.02 }).clamp(min, max);
    *value != before
}

/// A rotary control drawn as an arc with a small label underneath.
#[allow(clippy::too_many_arguments)]
pub fn knob(
    ui: &mut Ui,
    rect: Rect,
    id: impl std::hash::Hash,
    value: &mut f32,
    min: f32,
    max: f32,
    default: f32,
    color: Color32,
    label: &str,
) -> Response {
    let resp = ui.interact(rect, Id::new(id), Sense::click_and_drag());
    let changed = drag_value(ui, &resp, value, min, max, default, 160.0);
    let p = ui.painter();
    let r = (rect.width().min(rect.height() - 16.0) * 0.5 - 2.0).max(8.0);
    let c = pos2(rect.center().x, rect.top() + r + 3.0);
    let a0 = std::f32::consts::PI * 0.75;
    let sweep = std::f32::consts::PI * 1.5;
    let arc = |from: f32, to: f32, col: Color32, w: f32| {
        let n = 24;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = a0 + sweep * (from + (to - from) * i as f32 / n as f32);
                c + vec2(a.cos(), a.sin()) * r
            })
            .collect();
        p.add(Shape::line(pts, stroke(w, col)));
    };
    let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
    let moved = (*value - default).abs() > (max - min) * 0.002;
    let active = resp.hovered() || resp.dragged();
    // A dark collar around the cap, with the value lit inside it.
    arc(-0.02, 1.02, WELL, 4.6);
    let origin = if min < 0.0 && max > 0.0 { (0.0 - min) / (max - min) } else { 0.0 };
    if (t - origin).abs() > 0.004 {
        arc(origin.min(t), origin.max(t), if moved { color } else { TEXT_DIM }, 2.2);
    }
    // The cap and its pointer.
    let rc = r - 5.0;
    p.circle_filled(c + vec2(0.0, 2.0), rc + 0.5, alpha(Color32::BLACK, 0.38));
    p.circle_filled(c, rc, if active { KEY } else { WELL_HI });
    p.circle_stroke(c, rc - 0.5, stroke(1.0, alpha(Color32::WHITE, 0.12)));
    p.circle_stroke(c, rc * 0.62, stroke(1.0, alpha(Color32::BLACK, 0.25)));
    let a = a0 + sweep * t;
    let dir = vec2(a.cos(), a.sin());
    p.line_segment(
        [c + dir * rc * 0.25, c + dir * (rc - 1.0)],
        stroke(2.0, if moved { mix(color, Color32::WHITE, 0.35) } else { TEXT }),
    );
    p.text(
        pos2(c.x, c.y + r + 9.0),
        Align2::CENTER_CENTER,
        label,
        font(8.8),
        if moved || active { INK } else { INK_DIM },
    );
    let mut resp = resp;
    if changed {
        resp.mark_changed();
    }
    resp
}

/// Thin horizontal slider.
pub fn hslider(
    ui: &mut Ui,
    rect: Rect,
    id: impl std::hash::Hash,
    value: &mut f32,
    min: f32,
    max: f32,
    default: f32,
    color: Color32,
) -> Response {
    let mut resp = ui.interact(rect, Id::new(id), Sense::click_and_drag());
    let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.command || i.modifiers.alt));
    let pad = 5.0;
    let (x0, x1) = (rect.left() + pad, rect.right() - pad);
    let mut changed = false;
    if resp.double_clicked() || (resp.clicked() && ctrl) {
        *value = default;
        changed = true;
    } else if resp.dragged() {
        if shift {
            *value = (*value + resp.drag_delta().x / (x1 - x0) * (max - min) * 0.1).clamp(min, max);
        } else if let Some(pos) = resp.interact_pointer_pos() {
            *value = min + ((pos.x - x0) / (x1 - x0)).clamp(0.0, 1.0) * (max - min);
        }
        changed = true;
    }
    changed |= wheel_value(ui, &resp, value, min, max);
    let p = ui.painter();
    let y = rect.center().y;
    let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
    let moved = (*value - default).abs() > (max - min) * 0.002;
    let active = resp.hovered() || resp.dragged();
    well(p, Rect::from_min_max(pos2(x0 - 3.0, y - 2.5), pos2(x1 + 3.0, y + 2.5)), 2.5, WELL);
    let origin = if min < 0.0 && max > 0.0 { (0.0 - min) / (max - min) } else { 0.0 };
    let xo = x0 + (x1 - x0) * origin;
    let xv = x0 + (x1 - x0) * t;
    p.line_segment([pos2(xo, y), pos2(xv, y)], stroke(2.0, if moved { color } else { TEXT_DIM }));
    let face = cap(p, Rect::from_center_size(pos2(xv, y), vec2(8.0, 15.0)), 2.0, if active { Color32::WHITE } else { PLATE_HI }, false);
    p.line_segment([face.center_top() + vec2(0.0, 3.0), face.center_bottom() - vec2(0.0, 3.0)], stroke(1.2, INK));
    if changed {
        resp.mark_changed();
    }
    resp
}

/// Thin vertical slider (bottom = min).
pub fn vslider(
    ui: &mut Ui,
    rect: Rect,
    id: impl std::hash::Hash,
    value: &mut f32,
    min: f32,
    max: f32,
    default: f32,
    color: Color32,
) -> Response {
    let mut resp = ui.interact(rect, Id::new(id), Sense::click_and_drag());
    let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.command || i.modifiers.alt));
    let pad = 5.0;
    let (y0, y1) = (rect.bottom() - pad, rect.top() + pad);
    let mut changed = false;
    if resp.double_clicked() || (resp.clicked() && ctrl) {
        *value = default;
        changed = true;
    } else if resp.dragged() {
        if shift {
            *value = (*value - resp.drag_delta().y / (y0 - y1) * (max - min) * 0.1).clamp(min, max);
        } else if let Some(pos) = resp.interact_pointer_pos() {
            *value = min + ((y0 - pos.y) / (y0 - y1)).clamp(0.0, 1.0) * (max - min);
        }
        changed = true;
    }
    changed |= wheel_value(ui, &resp, value, min, max);
    let p = ui.painter();
    let x = rect.center().x;
    let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
    let yv = y0 + (y1 - y0) * t;
    let active = resp.hovered() || resp.dragged();
    well(p, Rect::from_min_max(pos2(x - 2.5, y1 - 4.0), pos2(x + 2.5, y0 + 4.0)), 2.5, WELL);
    p.line_segment([pos2(x, y0), pos2(x, yv)], stroke(2.0, color));
    let face = cap(p, Rect::from_center_size(pos2(x, yv), vec2(18.0, 9.0)), 2.0, if active { Color32::WHITE } else { PLATE_HI }, false);
    p.line_segment([face.left_center() + vec2(3.0, 0.0), face.right_center() - vec2(3.0, 0.0)], stroke(1.2, INK));
    if changed {
        resp.mark_changed();
    }
    resp
}

/// Two-handled range slider over 0..1. Returns true if changed.
pub fn range_slider(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash, lo: &mut f32, hi: &mut f32, color: Color32) -> Response {
    let id = Id::new(id);
    let mut resp = ui.interact(rect, id, Sense::click_and_drag());
    let pad = 6.0;
    let (x0, x1) = (rect.left() + pad, rect.right() - pad);
    let to_x = |v: f32| x0 + (x1 - x0) * v;
    let mut changed = false;
    if resp.double_clicked() {
        *lo = 0.0;
        *hi = 1.0;
        changed = true;
    } else if resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let v = ((pos.x - x0) / (x1 - x0)).clamp(0.0, 1.0);
            // Decide which handle is being dragged at the start of the gesture.
            let which: bool = if resp.drag_started() {
                // With both handles on top of each other, the side of the press decides.
                let w = if (*hi - *lo) < 0.03 { v >= *hi || *lo <= 0.001 } else { (v - *lo).abs() > (v - *hi).abs() || (v > *hi) };
                ui.ctx().data_mut(|d| d.insert_temp(id, w));
                w
            } else {
                ui.ctx().data(|d| d.get_temp(id)).unwrap_or(false)
            };
            if which {
                *hi = v.max(*lo + 0.01).min(1.0);
            } else {
                *lo = v.min(*hi - 0.01).max(0.0);
            }
            changed = true;
        }
    }
    let p = ui.painter();
    let y = rect.center().y;
    let full = *lo <= 0.001 && *hi >= 0.999;
    well(p, Rect::from_min_max(pos2(x0 - 4.0, y - 3.0), pos2(x1 + 4.0, y + 3.0)), 3.0, WELL);
    let col = if full { TEXT_DIM } else { color };
    p.line_segment([pos2(to_x(*lo), y), pos2(to_x(*hi), y)], stroke(2.4, col));
    let hov = resp.hovered() || resp.dragged();
    for v in [*lo, *hi] {
        cap(p, Rect::from_center_size(pos2(to_x(v), y), vec2(7.0, 15.0)), 2.0, if hov { Color32::WHITE } else { PLATE_HI }, false);
    }
    if changed {
        resp.mark_changed();
    }
    resp
}

/// A key with its label printed on the cap. `active` latches it down, lit in `color`.
pub fn button(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash, label: &str, active: bool, color: Color32) -> Response {
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    let hov = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let p = ui.painter();
    let fill = if active {
        if hov { mix(color, Color32::WHITE, 0.14) } else { color }
    } else if hov {
        Color32::from_rgb(248, 245, 237)
    } else {
        PLATE_HI
    };
    let face = cap(p, rect, 4.0, fill, active || down);
    p.text(face.center(), Align2::CENTER_CENTER, label, font(10.0), if active { on_color(color) } else { INK });
    resp
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Left,
    Right,
    Up,
    Down,
    First,
    Play,
    Stop,
    Lock,
    Heart,
    Dice,
    Refresh,
    Folder,
    Search,
    Close,
    Check,
    Load,
    Dot,
    Wave,
    Plus,
    Undo,
    Redo,
}

pub fn draw_icon(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32, filled: bool) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.5;
    let st = stroke(1.5, color);
    let tri = |pts: [Vec2; 3]| {
        p.add(Shape::convex_polygon(pts.iter().map(|v| c + *v * s).collect(), color, Stroke::NONE));
    };
    match icon {
        Icon::Left => tri([vec2(-0.55, 0.0), vec2(0.4, -0.6), vec2(0.4, 0.6)]),
        Icon::Right => tri([vec2(0.55, 0.0), vec2(-0.4, -0.6), vec2(-0.4, 0.6)]),
        Icon::Up => tri([vec2(0.0, -0.5), vec2(-0.6, 0.4), vec2(0.6, 0.4)]),
        Icon::Down => tri([vec2(0.0, 0.5), vec2(-0.6, -0.4), vec2(0.6, -0.4)]),
        Icon::First => {
            tri([vec2(-0.35, 0.0), vec2(0.55, -0.6), vec2(0.55, 0.6)]);
            p.line_segment([c + vec2(-0.55, -0.6) * s, c + vec2(-0.55, 0.6) * s], st);
        }
        Icon::Play => tri([vec2(0.7, 0.0), vec2(-0.45, -0.7), vec2(-0.45, 0.7)]),
        Icon::Stop => {
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(s * 1.1)), 1.5, color);
        }
        Icon::Lock => {
            let body = Rect::from_min_max(c + vec2(-0.55, -0.05) * s, c + vec2(0.55, 0.75) * s);
            if filled {
                p.rect_filled(body, 1.5, color);
            } else {
                p.rect_stroke(body, 1.5, st, StrokeKind::Inside);
            }
            let n = 10;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / n as f32);
                    c + vec2(a.cos() * 0.36, -0.1 + a.sin() * 0.55) * s
                })
                .collect();
            let pts = if filled { pts } else { pts.into_iter().map(|q| q + vec2(0.25 * s, 0.0)).collect() };
            p.add(Shape::line(pts, st));
        }
        Icon::Heart => {
            let n = 24;
            let pts: Vec<Pos2> = (0..n)
                .map(|i| {
                    let t = std::f32::consts::TAU * i as f32 / n as f32;
                    let x = 16.0 * t.sin().powi(3);
                    let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                    c + vec2(x, -y - 1.0) * (s / 18.0)
                })
                .collect();
            if filled {
                // The heart is concave: build it from a fan around the centre.
                let mut mesh = egui::Mesh::default();
                mesh.colored_vertex(c, color);
                for q in &pts {
                    mesh.colored_vertex(*q, color);
                }
                for i in 0..n as u32 {
                    mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n as u32);
                }
                p.add(Shape::mesh(mesh));
            } else {
                p.add(Shape::closed_line(pts, st));
            }
        }
        Icon::Dice => {
            let r = Rect::from_center_size(c, Vec2::splat(s * 1.45));
            p.rect_stroke(r, 2.5, st, StrokeKind::Inside);
            for d in [vec2(-0.35, -0.35), vec2(0.35, 0.35), vec2(0.0, 0.0), vec2(0.35, -0.35), vec2(-0.35, 0.35)] {
                p.circle_filled(c + d * s, s * 0.11 + 0.5, color);
            }
        }
        Icon::Refresh => {
            let n = 16;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let a = -0.3 + 5.0 * i as f32 / n as f32;
                    c + vec2(a.cos(), a.sin()) * s * 0.62
                })
                .collect();
            let end = *pts.last().unwrap();
            p.add(Shape::line(pts, st));
            p.add(Shape::convex_polygon(
                vec![end + vec2(0.35, -0.1) * s, end + vec2(-0.3, -0.3) * s, end + vec2(-0.05, 0.38) * s],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Folder => {
            let pts = vec![
                c + vec2(-0.7, -0.5) * s,
                c + vec2(-0.2, -0.5) * s,
                c + vec2(0.0, -0.28) * s,
                c + vec2(0.7, -0.28) * s,
                c + vec2(0.7, 0.55) * s,
                c + vec2(-0.7, 0.55) * s,
            ];
            p.add(Shape::closed_line(pts, st));
        }
        Icon::Search => {
            p.circle_stroke(c + vec2(-0.12, -0.12) * s, s * 0.45, st);
            p.line_segment([c + vec2(0.22, 0.22) * s, c + vec2(0.65, 0.65) * s], stroke(2.0, color));
        }
        Icon::Close => {
            p.line_segment([c + vec2(-0.45, -0.45) * s, c + vec2(0.45, 0.45) * s], st);
            p.line_segment([c + vec2(-0.45, 0.45) * s, c + vec2(0.45, -0.45) * s], st);
        }
        Icon::Check => {
            p.add(Shape::line(
                vec![c + vec2(-0.5, 0.0) * s, c + vec2(-0.15, 0.4) * s, c + vec2(0.55, -0.4) * s],
                stroke(2.0, color),
            ));
        }
        Icon::Load => {
            p.line_segment([c + vec2(0.6, 0.0) * s, c + vec2(-0.4, 0.0) * s], st);
            p.add(Shape::line(
                vec![c + vec2(0.0, -0.45) * s, c + vec2(-0.5, 0.0) * s, c + vec2(0.0, 0.45) * s],
                st,
            ));
        }
        Icon::Dot => {
            p.circle_filled(c, s * 0.45, color);
        }
        Icon::Wave => {
            for (i, h) in [0.3f32, 0.7, 0.45, 0.2].iter().enumerate() {
                let x = c.x + (i as f32 - 1.5) * s * 0.4;
                p.line_segment([pos2(x, c.y - h * s), pos2(x, c.y + h * s)], st);
            }
        }
        Icon::Undo | Icon::Redo => {
            // A three-quarter arc with an arrowhead; mirrored for redo.
            let m = if icon == Icon::Undo { 1.0 } else { -1.0 };
            let n = 14;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let a = -2.2 + 3.6 * i as f32 / n as f32;
                    c + vec2(m * a.sin(), -a.cos() * 0.9 + 0.15) * s * 0.62
                })
                .collect();
            let tip = pts[0];
            p.add(Shape::line(pts, st));
            p.add(Shape::convex_polygon(
                vec![tip + vec2(m * -0.42, 0.05) * s, tip + vec2(m * 0.2, -0.38) * s, tip + vec2(m * 0.18, 0.36) * s],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Plus => {
            p.line_segment([c + vec2(-0.5, 0.0) * s, c + vec2(0.5, 0.0) * s], st);
            p.line_segment([c + vec2(0.0, -0.5) * s, c + vec2(0.0, 0.5) * s], st);
        }
    }
}

/// Icon-only button, printed straight on the plate. `active` highlights it with `color`.
pub fn icon_button(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash, icon: Icon, active: bool, color: Color32) -> Response {
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    let col = if active {
        color
    } else if resp.hovered() {
        INK
    } else {
        INK_DIM
    };
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, alpha(Color32::BLACK, if resp.is_pointer_button_down_on() { 0.16 } else { 0.08 }));
    }
    draw_icon(ui.painter(), rect.shrink(rect.width().min(rect.height()) * 0.15), icon, col, active);
    resp
}

/// Small dark rubber key with a letter (M, S, ...); lights up in `color` when on.
pub fn letter_toggle(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash, letter: &str, on: bool, color: Color32) -> Response {
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    let down = resp.is_pointer_button_down_on();
    let p = ui.painter();
    let fill = if on {
        color
    } else if resp.hovered() {
        mix(KEY, Color32::WHITE, 0.12)
    } else {
        KEY
    };
    let face = cap(p, rect, 3.0, fill, on || down);
    p.text(face.center(), Align2::CENTER_CENTER, letter, font(9.5), if on { on_color(color) } else { TEXT });
    resp
}

/// Draws a waveform overview inside a rect.
pub fn waveform(p: &egui::Painter, rect: Rect, peaks: &[f32], color: Color32) {
    if peaks.is_empty() {
        return;
    }
    let max = peaks.iter().cloned().fold(1e-6f32, f32::max);
    let n = peaks.len();
    let w = rect.width() / n as f32;
    for (i, v) in peaks.iter().enumerate() {
        let h = (v / max).sqrt() * rect.height() * 0.5;
        let x = rect.left() + (i as f32 + 0.5) * w;
        p.line_segment(
            [pos2(x, rect.center().y - h.max(0.5)), pos2(x, rect.center().y + h.max(0.5))],
            stroke((w * 0.7).clamp(1.0, 2.5), color),
        );
    }
}

/// `Stroke::new` with a concrete width type.
pub fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke { width, color }
}

/// A ridged tab that can be dragged out of the window.
pub fn drag_handle(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash, label: &str) -> Response {
    let resp = ui.interact(rect, Id::new(id), Sense::click_and_drag());
    let active = resp.hovered() || resp.dragged();
    let p = ui.painter();
    let face = cap(p, rect, 4.0, if active { Color32::from_rgb(248, 245, 237) } else { PLATE_HI }, resp.dragged());
    for gx in 0..3 {
        let x = face.left() + 7.0 + gx as f32 * 3.5;
        p.line_segment([pos2(x, face.top() + 6.0), pos2(x, face.bottom() - 6.0)], stroke(1.2, if active { ACCENT } else { INK_DIM }));
    }
    p.text(pos2(face.left() + 21.0, face.center().y), Align2::LEFT_CENTER, label, font(10.0), INK);
    resp
}
