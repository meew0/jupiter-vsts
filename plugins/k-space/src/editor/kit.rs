//! Theme and hand-painted widgets: everything that makes the panel look like a piece of
//! hardware rather than a form.

use nih_plug::prelude::*;
use nih_plug_egui::egui::{
    self, epaint, pos2, text::LayoutJob, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Painter, Pos2,
    Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};
use std::sync::Arc;

pub const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

// Housing
pub const CHASSIS_TOP: Color32 = rgb(236, 239, 242);
pub const CHASSIS_BOTTOM: Color32 = rgb(219, 224, 229);
pub const CARD: Color32 = rgb(247, 248, 250);
pub const CARD_EDGE: Color32 = rgb(198, 205, 212);
pub const GROOVE: Color32 = rgb(207, 213, 220);
pub const INK: Color32 = rgb(31, 42, 51);
pub const INK_SOFT: Color32 = rgb(84, 96, 108);
pub const INK_DIM: Color32 = rgb(128, 139, 150);
pub const OFF: Color32 = rgb(176, 184, 193);
// Accents
pub const TEAL: Color32 = rgb(0, 146, 153);
pub const TEAL_DARK: Color32 = rgb(0, 112, 120);
pub const ICE: Color32 = rgb(58, 142, 214);
pub const AMBER: Color32 = rgb(240, 138, 36);
pub const GREEN: Color32 = rgb(46, 170, 96);
// Monitor
pub const SCREEN: Color32 = rgb(10, 19, 26);
pub const SCREEN_GRID: Color32 = rgb(24, 40, 51);
pub const SCREEN_TEXT: Color32 = rgb(150, 190, 204);
pub const SCREEN_DIM: Color32 = rgb(84, 116, 130);
pub const COIL: [Color32; 3] = [rgb(79, 200, 255), rgb(255, 184, 77), rgb(118, 226, 136)];
/// The coil colours, darkened for use on the light housing.
pub const COIL_INK: [Color32; 3] = [rgb(22, 138, 200), rgb(222, 138, 16), rgb(46, 160, 78)];

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn condensed(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("condensed".into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_static(bytes)));
    };
    add("barlow", include_bytes!("../../assets/fonts/Barlow-Medium.ttf"));
    add("barlow-semibold", include_bytes!("../../assets/fonts/Barlow-SemiBold.ttf"));
    add("barlow-condensed", include_bytes!("../../assets/fonts/BarlowSemiCondensed-Medium.ttf"));
    add("plex-mono", include_bytes!("../../assets/fonts/IBMPlexMono-Medium.ttf"));
    fonts.families.insert(FontFamily::Proportional, vec!["barlow".into()]);
    fonts.families.insert(FontFamily::Monospace, vec!["plex-mono".into()]);
    fonts.families.insert(FontFamily::Name("semibold".into()), vec!["barlow-semibold".into()]);
    fonts.families.insert(FontFamily::Name("condensed".into()), vec!["barlow-condensed".into()]);
    ctx.set_fonts(fonts);
}

pub fn install_style(ctx: &egui::Context) {
    let mut v = egui::Visuals::light();
    v.panel_fill = CHASSIS_BOTTOM;
    v.window_fill = CARD;
    v.override_text_color = Some(INK);
    v.widgets.inactive.weak_bg_fill = CARD;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, CARD_EDGE);
    v.widgets.hovered.weak_bg_fill = Color32::WHITE;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, TEAL);
    v.widgets.open.weak_bg_fill = Color32::WHITE;
    v.selection.bg_fill = rgb(196, 232, 234);
    v.selection.stroke = Stroke::new(1.0_f32, TEAL_DARK);
    v.window_corner_radius = CornerRadius::same(6);
    ctx.set_visuals(v);
}

// ---------------------------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------------------------

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a)
}

/// Text with optional letter spacing, the way labels are printed on equipment.
pub fn text(p: &Painter, pos: Pos2, align: Align2, s: &str, font: FontId, color: Color32, spacing: f32) -> Rect {
    let mut job = LayoutJob::simple_singleline(s.to_owned(), font, color);
    job.sections[0].format.extra_letter_spacing = spacing;
    let galley = p.layout_job(job);
    let rect = align.anchor_size(pos, galley.size() - vec2(spacing, 0.0));
    p.galley(rect.min, galley, color);
    rect
}

/// A small caption in capitals.
pub fn caption(p: &Painter, pos: Pos2, align: Align2, s: &str, color: Color32) {
    text(p, pos, align, s, condensed(11.5), color, 0.7);
}

/// How wide `caption` draws `s`.
pub fn caption_width(p: &Painter, s: &str) -> f32 {
    let mut job = LayoutJob::simple_singleline(s.to_owned(), condensed(11.5), Color32::WHITE);
    job.sections[0].format.extra_letter_spacing = 0.7;
    p.layout_job(job).size().x - 0.7
}

fn rounded_outline(rect: Rect, r: f32) -> Vec<Pos2> {
    let r = r.min(0.5 * rect.width()).min(0.5 * rect.height());
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -0.5 * std::f32::consts::PI),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 0.5 * std::f32::consts::PI),
        (pos2(rect.left() + r, rect.top() + r), std::f32::consts::PI),
    ];
    let mut pts = Vec::with_capacity(28);
    for (c, a0) in corners {
        for i in 0..=6 {
            let a = a0 + 0.5 * std::f32::consts::PI * i as f32 / 6.0;
            pts.push(c + r * vec2(a.cos(), a.sin()));
        }
    }
    pts
}

/// A rounded rectangle with a vertical gradient, and a crisp border on top of it.
pub fn plate(p: &Painter, rect: Rect, radius: f32, top: Color32, bottom: Color32, border: Color32) {
    let pts = rounded_outline(rect, radius);
    let mut mesh = epaint::Mesh::default();
    let shade = |y: f32| mix(top, bottom, (y - rect.top()) / rect.height().max(1.0));
    mesh.colored_vertex(rect.center(), shade(rect.center().y));
    for q in &pts {
        mesh.colored_vertex(*q, shade(q.y));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(mesh));
    p.rect_stroke(rect, CornerRadius::same(radius as u8), Stroke::new(1.0_f32, border), StrokeKind::Inside);
}

/// A disc with a vertical gradient.
pub fn disc(p: &Painter, c: Pos2, r: f32, top: Color32, bottom: Color32, border: Color32) {
    let mut mesh = epaint::Mesh::default();
    mesh.colored_vertex(c, mix(top, bottom, 0.5));
    let n = 48u32;
    for i in 0..n {
        let a = std::f32::consts::TAU * i as f32 / n as f32;
        let q = c + r * vec2(a.cos(), a.sin());
        mesh.colored_vertex(q, mix(top, bottom, 0.5 + 0.5 * a.sin()));
    }
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(mesh));
    p.circle_stroke(c, r - 0.5, Stroke::new(1.0_f32, border));
}

/// A soft round shadow or glow: `color` at `inner`, fading to nothing at `outer`.
pub fn halo(p: &Painter, c: Pos2, inner: f32, outer: f32, color: Color32) {
    let mut mesh = epaint::Mesh::default();
    let n = 40u32;
    mesh.colored_vertex(c, color);
    for i in 0..n {
        let a = std::f32::consts::TAU * i as f32 / n as f32;
        let d = vec2(a.cos(), a.sin());
        mesh.colored_vertex(c + inner * d, color);
        mesh.colored_vertex(c + outer * d, Color32::TRANSPARENT);
    }
    for i in 0..n {
        let (a, b) = (1 + 2 * i, 1 + 2 * ((i + 1) % n));
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + 1, b);
        mesh.add_triangle(b, a + 1, b + 1);
    }
    p.add(Shape::mesh(mesh));
}

pub fn shadow(p: &Painter, rect: Rect, radius: f32, blur: u8, dy: i8, strength: u8) {
    let s = epaint::Shadow { offset: [0, dy], blur, spread: 0, color: Color32::from_black_alpha(strength) };
    p.add(s.as_shape(rect, CornerRadius::same(radius as u8)));
}

/// A raised card of the housing.
pub fn card(p: &Painter, rect: Rect) {
    shadow(p, rect, 9.0, 14, 3, 34);
    plate(p, rect, 9.0, rgb(250, 251, 252), rgb(241, 243, 246), CARD_EDGE);
    // The light catches the top edge.
    p.line_segment(
        [rect.left_top() + vec2(9.0, 1.0), rect.right_top() + vec2(-9.0, 1.0)],
        Stroke::new(1.0_f32, Color32::WHITE),
    );
}

pub fn card_title(p: &Painter, rect: Rect, title: &str) {
    p.rect_filled(Rect::from_min_size(rect.left_top() + vec2(14.0, 14.0), vec2(3.0, 11.0)), CornerRadius::same(1), TEAL);
    text(p, rect.left_top() + vec2(23.0, 18.5), Align2::LEFT_CENTER, title, semibold(12.5), INK_SOFT, 1.2);
}

/// A recessed area: a groove milled into the housing.
pub fn recess(p: &Painter, rect: Rect, radius: f32) {
    plate(p, rect, radius, rgb(196, 203, 211), rgb(214, 220, 226), rgb(180, 188, 197));
}

pub fn arc(center: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    let n = ((to - from).abs() * 14.0).ceil().max(2.0) as usize;
    (0..=n)
        .map(|i| {
            let a = from + (to - from) * i as f32 / n as f32;
            center + radius * vec2(a.cos(), a.sin())
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------------------------

pub use jupiter_common::gui::{set_param as set, set_param_normalized as set_norm};

/// Shared drag behaviour: drag along `axis` over `travel` pixels for the full range, shift
/// for fine control, double click to reset, mouse wheel to nudge.
fn drag_param<P: Param>(ui: &Ui, setter: &ParamSetter, param: &P, rect: Rect, axis: Vec2, travel: f32) -> egui::Response {
    let id = egui::Id::new(("kspace", param.name()));
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    if resp.drag_started() {
        setter.begin_set_parameter(param);
        ui.memory_mut(|m| m.data.insert_temp(id, param.unmodulated_normalized_value()));
    }
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.12 } else { 1.0 };
        let d = resp.drag_delta();
        let v: f32 = ui.memory(|m| m.data.get_temp(id)).unwrap_or(0.5);
        let v = (v + (d.x * axis.x + d.y * axis.y) / travel * fine).clamp(0.0, 1.0);
        ui.memory_mut(|m| m.data.insert_temp(id, v));
        setter.set_parameter_normalized(param, v);
    }
    if resp.drag_stopped() {
        setter.end_set_parameter(param);
    }
    if resp.double_clicked() {
        set_norm(setter, param, param.default_normalized_value());
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.raw_scroll_delta.y);
        if scroll != 0.0 {
            let step = match param.step_count() {
                Some(n) => 1.0 / n as f32,
                None => 0.02,
            };
            set_norm(setter, param, (param.unmodulated_normalized_value() + step * scroll.signum()).clamp(0.0, 1.0));
        }
    }
    resp
}

pub struct Knob<'a> {
    pub name: &'a str,
    pub tip: &'a str,
    pub radius: f32,
    /// A control that does nothing for the current sequence is greyed out, but still works.
    pub enabled: bool,
    /// Draw the ring from the middle.
    pub bipolar: bool,
    pub color: Color32,
}

impl<'a> Knob<'a> {
    pub fn new(name: &'a str, tip: &'a str) -> Self {
        Self { name, tip, radius: 20.0, enabled: true, bipolar: false, color: TEAL }
    }

    pub fn radius(mut self, r: f32) -> Self {
        self.radius = r;
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    pub fn bipolar(mut self) -> Self {
        self.bipolar = true;
        self
    }

    /// A rotary control with a lit ring around it. `center` is the centre of the cap.
    pub fn show<P: Param>(self, ui: &Ui, setter: &ParamSetter, param: &P, center: Pos2) {
        let r = self.radius;
        let hit = Rect::from_center_size(center, vec2(2.0 * r + 24.0, 2.0 * r + 48.0));
        let resp = drag_param(ui, setter, param, hit, vec2(0.25, -1.0), 190.0);
        let hot = resp.hovered() || resp.dragged();
        if !self.tip.is_empty() {
            resp.on_hover_text(self.tip);
        }

        let p = ui.painter();
        let v = param.unmodulated_normalized_value();
        let (a0, a1) = (0.75 * std::f32::consts::PI, 2.25 * std::f32::consts::PI);
        let av = a0 + (a1 - a0) * v;
        let lit = if self.enabled { self.color } else { OFF };

        if !self.enabled {
            // Out of use: no light in the ring, a flat grey cap, a faint pointer.
            let faint = rgb(205, 211, 218);
            p.add(Shape::dashed_line(&arc(center, r + 6.5, a0, a1), Stroke::new(1.5_f32, faint), 2.5, 3.5));
            p.circle_filled(center, r, rgb(229, 233, 237));
            p.circle_stroke(center, r - 0.5, Stroke::new(1.0_f32, faint));
            let dir = vec2(av.cos(), av.sin());
            p.line_segment([center + dir * (0.34 * r), center + dir * (r - 4.5)], Stroke::new(2.0_f32, rgb(190, 197, 205)));
            caption(p, center - vec2(0.0, r + 14.0), Align2::CENTER_BOTTOM, self.name, OFF);
            text(p, center + vec2(0.0, r + 12.0), Align2::CENTER_TOP, &param.to_string(), regular(12.5), OFF, 0.0);
            return;
        }

        // The ring: a groove with the lit part of the scale in it.
        let ring = r + 6.5;
        p.add(Shape::line(arc(center, ring, a0, a1), Stroke::new(3.6_f32, GROOVE)));
        let from = if self.bipolar { 0.5 * (a0 + a1) } else { a0 };
        if (av - from).abs() > 0.02 {
            p.add(Shape::line(arc(center, ring, from, av), Stroke::new(5.5_f32, alpha(lit, 0.22))));
            p.add(Shape::line(arc(center, ring, from, av), Stroke::new(2.6_f32, lit)));
        }

        // The cap: shadow underneath, a turned rim, a slightly domed top.
        halo(p, center + vec2(0.0, 0.16 * r + 1.5), 0.82 * r, r + 5.0, Color32::from_black_alpha(70));
        disc(p, center, r, rgb(255, 255, 255), rgb(176, 184, 193), rgb(150, 159, 169));
        let lift = if hot { 6 } else { 0 };
        disc(
            p,
            center,
            r - 2.6,
            rgb(238 + lift, 241 + lift, 244 + lift),
            rgb(216 + lift, 221 + lift, 227 + lift),
            rgb(205, 211, 218),
        );
        let dir = vec2(av.cos(), av.sin());
        p.line_segment([center + dir * (0.34 * r), center + dir * (r - 4.5)], Stroke::new(2.4_f32, TEAL_DARK));

        caption(p, center - vec2(0.0, r + 14.0), Align2::CENTER_BOTTOM, self.name, INK_SOFT);
        text(p, center + vec2(0.0, r + 12.0), Align2::CENTER_TOP, &param.to_string(), regular(12.5), INK, 0.0);
    }
}
/// A key with a lamp in it. Returns whether it was clicked.
pub fn key(ui: &Ui, rect: Rect, id: impl std::hash::Hash, label: &str, on: bool, color: Color32, tip: &str) -> bool {
    let resp = ui.interact(rect, egui::Id::new(("kspace-key", id)), Sense::click());
    let (hovered, down, clicked) = (resp.hovered(), resp.is_pointer_button_down_on(), resp.clicked());
    if !tip.is_empty() {
        resp.on_hover_text(tip);
    }
    let p = ui.painter();
    if !on && !down {
        shadow(p, rect, 5.0, 4, 1, 42);
    }
    let (top, bottom, border) = if on {
        (mix(Color32::WHITE, color, 0.20), mix(Color32::WHITE, color, 0.10), mix(color, INK, 0.1))
    } else if down {
        (rgb(222, 227, 232), rgb(232, 236, 240), rgb(160, 169, 179))
    } else if hovered {
        (Color32::WHITE, rgb(236, 239, 243), rgb(150, 160, 171))
    } else {
        (rgb(253, 253, 254), rgb(228, 232, 237), rgb(176, 184, 193))
    };
    plate(p, rect, 5.0, top, bottom, border);
    // The lamp.
    let lamp = pos2(rect.left() + 10.0, rect.center().y);
    if on {
        halo(p, lamp, 1.5, 7.0, alpha(color, 0.55));
        p.circle_filled(lamp, 2.6, color);
    } else {
        p.circle_filled(lamp, 2.6, rgb(190, 197, 205));
        p.circle_stroke(lamp, 2.6, Stroke::new(0.8_f32, rgb(160, 169, 179)));
    }
    let ink = if on { mix(color, INK, 0.55) } else { INK_SOFT };
    text(p, rect.center() + vec2(6.0, 0.0), Align2::CENTER_CENTER, label, condensed(12.0), ink, 0.5);
    clicked
}

/// A key with a lamp bar along its top and a name that may take two lines: the channel
/// buttons of the mixer.
/// `enabled` is false for a key whose channel does nothing at the moment: it still switches,
/// but it is drawn out of use, flat and with a dashed edge, and only a dot tells its state.
pub fn label_key(ui: &Ui, rect: Rect, id: impl std::hash::Hash, label: &str, on: bool, color: Color32, tip: &str, enabled: bool) -> bool {
    let resp = ui.interact(rect, egui::Id::new(("kspace-label-key", id)), Sense::click());
    let (hovered, down, clicked) = (resp.hovered(), resp.is_pointer_button_down_on(), resp.clicked());
    if !tip.is_empty() {
        resp.on_hover_text(tip);
    }
    let p = ui.painter();
    if !enabled {
        let faint = if hovered { rgb(176, 184, 193) } else { rgb(205, 211, 218) };
        p.rect_filled(rect, CornerRadius::same(5), rgb(236, 239, 242));
        let mut edge = rounded_outline(rect.shrink(0.5), 5.0);
        edge.push(edge[0]);
        p.add(Shape::dashed_line(&edge, Stroke::new(1.2_f32, faint), 2.5, 3.0));
        let lamp = Rect::from_min_size(pos2(rect.center().x - 11.0, rect.top() + 5.0), vec2(22.0, 3.0));
        if on {
            p.rect_stroke(lamp, CornerRadius::same(1), Stroke::new(1.0_f32, rgb(190, 197, 205)), StrokeKind::Inside);
        }
        let mut job = LayoutJob::simple(label.to_owned(), condensed(12.0), OFF, rect.width() - 6.0);
        job.halign = egui::Align::Center;
        let galley = p.layout_job(job);
        let h = galley.size().y;
        p.galley(pos2(rect.center().x, rect.center().y + 3.5 - 0.5 * h), galley, OFF);
        return clicked;
    }
    if !on && !down {
        shadow(p, rect, 5.0, 4, 1, 42);
    }
    let (top, bottom, border) = if on {
        (mix(Color32::WHITE, color, 0.20), mix(Color32::WHITE, color, 0.10), mix(color, INK, 0.1))
    } else if down {
        (rgb(222, 227, 232), rgb(232, 236, 240), rgb(160, 169, 179))
    } else if hovered {
        (Color32::WHITE, rgb(236, 239, 243), rgb(150, 160, 171))
    } else {
        (rgb(246, 247, 249), rgb(224, 228, 233), rgb(176, 184, 193))
    };
    plate(p, rect, 5.0, top, bottom, border);
    let lamp = Rect::from_min_size(pos2(rect.center().x - 11.0, rect.top() + 5.0), vec2(22.0, 3.0));
    if on {
        p.rect_filled(lamp.expand(2.0), CornerRadius::same(3), alpha(color, 0.28));
        p.rect_filled(lamp, CornerRadius::same(1), color);
    } else {
        p.rect_filled(lamp, CornerRadius::same(1), rgb(190, 197, 205));
    }
    let ink = if on { mix(color, INK, 0.6) } else { INK_DIM };
    let mut job = LayoutJob::simple(label.to_owned(), condensed(12.0), ink, rect.width() - 6.0);
    job.halign = egui::Align::Center;
    let galley = p.layout_job(job);
    let h = galley.size().y;
    p.galley(pos2(rect.center().x, rect.center().y + 3.5 - 0.5 * h), galley, ink);
    clicked
}

/// A small key with an arrow on it.
pub fn arrow_key(ui: &Ui, rect: Rect, id: impl std::hash::Hash, forward: bool, tip: &str) -> bool {
    let resp = ui.interact(rect, egui::Id::new(("kspace-key", id)), Sense::click());
    let (hovered, down, clicked) = (resp.hovered(), resp.is_pointer_button_down_on(), resp.clicked());
    resp.on_hover_text(tip);
    let p = ui.painter();
    if !down {
        shadow(p, rect, 5.0, 4, 1, 42);
    }
    let (top, bottom) = if down { (rgb(222, 227, 232), rgb(232, 236, 240)) } else { (rgb(253, 253, 254), rgb(228, 232, 237)) };
    plate(p, rect, 5.0, top, bottom, if hovered { rgb(150, 160, 171) } else { rgb(176, 184, 193) });
    let (c, d) = (rect.center(), if forward { 1.0 } else { -1.0 });
    let pts = vec![c + vec2(-2.5 * d, -5.0), c + vec2(3.0 * d, 0.0), c + vec2(-2.5 * d, 5.0)];
    p.add(Shape::line(pts, Stroke::new(1.8_f32, if hovered { TEAL_DARK } else { INK_SOFT })));
    clicked
}

pub fn toggle(ui: &Ui, setter: &ParamSetter, param: &BoolParam, rect: Rect, label: &str, color: Color32, tip: &str) {
    if key(ui, rect, param.name(), label, param.value(), color, tip) {
        set(setter, param, !param.value());
    }
}

/// A slide switch with one position per value of a discrete parameter.
pub fn selector<P: Param>(ui: &Ui, setter: &ParamSetter, param: &P, rect: Rect, names: &[&str], tips: &[&str]) {
    let n = names.len();
    let steps = (n - 1).max(1) as f32;
    let current = (param.unmodulated_normalized_value() * steps).round() as usize;
    recess(ui.painter(), rect, 6.0);
    let w = (rect.width() - 4.0) / n as f32;
    for (i, name) in names.iter().enumerate() {
        let cell = Rect::from_min_size(rect.left_top() + vec2(2.0 + i as f32 * w, 2.0), vec2(w, rect.height() - 4.0));
        let resp = ui.interact(cell, egui::Id::new(("kspace-sel", param.name(), i)), Sense::click());
        let hovered = resp.hovered();
        if resp.clicked() {
            set_norm(setter, param, i as f32 / steps);
        }
        if let Some(tip) = tips.get(i) {
            resp.on_hover_text(*tip);
        }
        let p = ui.painter();
        if i == current {
            shadow(p, cell.shrink(1.0), 4.0, 4, 1, 60);
            plate(p, cell.shrink(0.5), 4.5, Color32::WHITE, rgb(232, 236, 240), rgb(168, 177, 187));
            p.rect_filled(
                Rect::from_min_size(pos2(cell.center().x - 9.0, cell.bottom() - 4.5), vec2(18.0, 2.0)),
                CornerRadius::same(1),
                TEAL,
            );
        }
        let ink = if i == current { INK } else if hovered { INK_SOFT } else { INK_DIM };
        text(p, cell.center() - vec2(0.0, 1.0), Align2::CENTER_CENTER, name, condensed(12.0), ink, 0.5);
    }
}

/// A mixer fader: a slot with a lit level and a cap that slides in it.
/// `enabled` is false for a fader that does nothing at the moment: it still moves, but it is
/// drawn out of use, the way a knob is.
pub fn fader<P: Param>(ui: &Ui, setter: &ParamSetter, param: &P, rect: Rect, color: Color32, on: bool, enabled: bool) {
    let travel = rect.height() - 16.0;
    drag_param(ui, setter, param, rect, vec2(0.0, -1.0), travel);
    let p = ui.painter();
    let v = param.unmodulated_normalized_value();
    let x = rect.center().x;
    let (y0, y1) = (rect.bottom() - 8.0, rect.top() + 8.0);
    if !enabled {
        // Out of use: a dashed track without scale or light, a flat grey cap, a faint mark.
        let faint = rgb(205, 211, 218);
        p.add(Shape::dashed_line(&[pos2(x, y1 - 3.0), pos2(x, y0 + 3.0)], Stroke::new(1.5_f32, faint), 2.5, 3.5));
        let cap = Rect::from_center_size(pos2(x, y0 + (y1 - y0) * v), vec2(24.0, 14.0));
        p.rect_filled(cap, CornerRadius::same(3), rgb(229, 233, 237));
        p.rect_stroke(cap, CornerRadius::same(3), Stroke::new(1.0_f32, faint), StrokeKind::Inside);
        p.line_segment([pos2(cap.left() + 4.0, cap.center().y), pos2(cap.right() - 4.0, cap.center().y)], Stroke::new(2.0_f32, rgb(190, 197, 205)));
        return;
    }
    // Scale marks.
    for i in 0..=6 {
        let y = y0 + (y1 - y0) * i as f32 / 6.0;
        let len = if i % 3 == 0 { 7.0 } else { 4.0 };
        p.line_segment([pos2(x - 14.0, y), pos2(x - 14.0 + len, y)], Stroke::new(1.0_f32, rgb(186, 194, 203)));
        p.line_segment([pos2(x + 14.0 - len, y), pos2(x + 14.0, y)], Stroke::new(1.0_f32, rgb(186, 194, 203)));
    }
    let slot = Rect::from_min_max(pos2(x - 2.5, y1 - 3.0), pos2(x + 2.5, y0 + 3.0));
    plate(p, slot, 2.5, rgb(150, 159, 169), rgb(178, 186, 195), rgb(140, 149, 159));
    let y = y0 + (y1 - y0) * v;
    let lit = if on { color } else { OFF };
    p.rect_filled(Rect::from_min_max(pos2(x - 1.2, y), pos2(x + 1.2, y0 + 2.0)), CornerRadius::same(1), lit);
    let cap = Rect::from_center_size(pos2(x, y), vec2(24.0, 14.0));
    shadow(p, cap.translate(vec2(0.0, 1.0)), 3.0, 5, 2, 80);
    plate(p, cap, 3.0, Color32::WHITE, rgb(205, 211, 218), rgb(140, 149, 159));
    p.line_segment([pos2(cap.left() + 4.0, y), pos2(cap.right() - 4.0, y)], Stroke::new(2.0_f32, lit));
}
