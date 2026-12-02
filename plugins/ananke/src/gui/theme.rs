//! Pigment and type. The panel is painted in ultramarine, the blue ground from lapis lazuli:
//! deep where the chart is sunk into it, lighter where a control stands out of it. Everything
//! written or ruled on it is the pale white of the stone's calcite, and whatever is set or
//! sounding is picked out in the gold of its pyrite.

use std::sync::Arc;

use nih_plug_egui::egui::text::{LayoutJob, TextFormat};
use nih_plug_egui::egui::{self, epaint, pos2, vec2, Align2, Color32, ColorImage, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

pub use jupiter_common::gui::{alpha, mix, text};

pub const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

// The ground.
pub const GROUND_TOP: Color32 = rgb(30, 50, 200);
pub const GROUND_BOTTOM: Color32 = rgb(17, 29, 146);
// Sunk into it.
pub const WELL_TOP: Color32 = rgb(5, 9, 62);
pub const WELL_BOTTOM: Color32 = rgb(8, 16, 88);
// Standing out of it.
pub const RAISED_TOP: Color32 = rgb(58, 84, 238);
pub const RAISED_BOTTOM: Color32 = rgb(24, 40, 170);
/// The brightest the blue itself gets: glows, and the middle of the spectrogram.
pub const ELECTRIC: Color32 = rgb(96, 128, 255);
// Calcite.
pub const ICE: Color32 = rgb(238, 242, 255);
pub const ICE_SOFT: Color32 = rgb(182, 194, 250);
pub const ICE_DIM: Color32 = rgb(126, 142, 228);
// Pyrite.
pub const GOLD: Color32 = rgb(247, 198, 88);
pub const GOLD_HOT: Color32 = rgb(255, 229, 158);
/// For text on a light fill.
pub const INK: Color32 = rgb(10, 18, 96);

pub fn stroke(w: f32, c: Color32) -> Stroke {
    Stroke::new(w, c)
}

/// The wordmark.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

/// Figures.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

const CAPS_SPACING: f32 = 0.11;

/// Letterspaced capitals, the voice of every control name.
pub fn caps(p: &Painter, pos: Pos2, align: Align2, s: &str, size: f32, color: Color32) -> Rect {
    text(p, pos, align, &s.to_uppercase(), semibold(size), color, size * CAPS_SPACING)
}

pub fn caps_width(p: &Painter, s: &str, size: f32) -> f32 {
    let spacing = size * CAPS_SPACING;
    let job = LayoutJob::single_section(s.to_uppercase(), TextFormat { font_id: semibold(size), extra_letter_spacing: spacing, ..Default::default() });
    (p.layout_job(job).size().x - spacing).max(0.0)
}

/// One line of text that ends in an ellipsis if it would run past `width`.
pub fn line(p: &Painter, pos: Pos2, s: &str, font: FontId, color: Color32, width: f32) {
    let mut job = LayoutJob::single_section(s.to_owned(), TextFormat { font_id: font, color, ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 1, break_anywhere: false, overflow_character: Some('…') };
    let galley = p.layout_job(job);
    let rect = Align2::LEFT_CENTER.anchor_size(pos, galley.size());
    p.galley(rect.min, galley, color);
}

/// Text set in up to two lines within `width`, from its top left corner.
pub fn paragraph(p: &Painter, pos: Pos2, s: &str, font: FontId, color: Color32, width: f32) {
    let mut job = LayoutJob::single_section(s.to_owned(), TextFormat { font_id: font, color, ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 2, break_anywhere: false, overflow_character: Some('…') };
    p.galley(pos, p.layout_job(job), color);
}

pub fn width_of(p: &Painter, s: &str, font: FontId) -> f32 {
    p.layout_no_wrap(s.to_owned(), font, Color32::WHITE).size().x
}

fn rounded_outline(rect: Rect, r: f32) -> Vec<Pos2> {
    use std::f32::consts::PI;
    let r = r.min(0.5 * rect.width()).min(0.5 * rect.height());
    let corners = [(pos2(rect.right() - r, rect.top() + r), -0.5 * PI), (pos2(rect.right() - r, rect.bottom() - r), 0.0), (pos2(rect.left() + r, rect.bottom() - r), 0.5 * PI), (pos2(rect.left() + r, rect.top() + r), PI)];
    let mut pts = Vec::with_capacity(36);
    for (c, a0) in corners {
        for i in 0..=8 {
            let a = a0 + 0.5 * PI * i as f32 / 8.0;
            pts.push(c + r * vec2(a.cos(), a.sin()));
        }
    }
    pts
}

/// Fills a convex outline with colours that may differ from point to point, with soft edges:
/// what egui does for its own shapes, which a mesh made by hand does not get.
fn fan(p: &Painter, centre: Pos2, outline: &[Pos2], colour: impl Fn(Pos2) -> Color32) {
    let feather = 1.0 / p.ctx().pixels_per_point();
    let n = outline.len();
    let mut mesh = epaint::Mesh::default();
    mesh.colored_vertex(centre, colour(centre));
    for i in 0..n {
        // Outwards, across the line through the two neighbours.
        let along = outline[(i + 1) % n] - outline[(i + n - 1) % n];
        let mut out = if along.length() > 1e-4 { vec2(along.y, -along.x).normalized() } else { (outline[i] - centre).normalized() };
        if out.dot(outline[i] - centre) < 0.0 {
            out = -out;
        }
        mesh.colored_vertex(outline[i] - out * 0.5 * feather, colour(outline[i]));
        mesh.colored_vertex(outline[i] + out * 0.5 * feather, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        let (a, a_out, b, b_out) = (1 + 2 * i, 2 + 2 * i, 1 + 2 * j, 2 + 2 * j);
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a_out, b);
        mesh.add_triangle(b, a_out, b_out);
    }
    p.add(Shape::mesh(mesh));
}

/// A rounded rectangle filled with a vertical gradient.
pub fn gradient(p: &Painter, rect: Rect, radius: f32, top: Color32, bottom: Color32) {
    let shade = |q: Pos2| blend(top, bottom, (q.y - rect.top()) / rect.height().max(1.0));
    if radius < 0.5 {
        let mut mesh = epaint::Mesh::default();
        for q in [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()] {
            mesh.colored_vertex(q, shade(q));
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(Shape::mesh(mesh));
        return;
    }
    fan(p, rect.center(), &rounded_outline(rect, radius), shade);
}

/// Like `mix`, but keeps alpha, for fills that are partly see-through.
pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

/// A disc with a vertical gradient.
pub fn disc(p: &Painter, c: Pos2, r: f32, top: Color32, bottom: Color32) {
    let n = 64;
    let outline: Vec<Pos2> = (0..n).map(|i| c + r * egui::Vec2::angled(std::f32::consts::TAU * i as f32 / n as f32)).collect();
    fan(p, c, &outline, |q| blend(top, bottom, 0.5 + 0.5 * (q.y - c.y) / r));
}

/// A soft round glow: `color` at the centre, nothing at `radius`.
pub fn glow(p: &Painter, c: Pos2, radius: f32, color: Color32) {
    let mut mesh = epaint::Mesh::default();
    mesh.colored_vertex(c, color);
    let n = 32u32;
    for i in 0..n {
        let a = std::f32::consts::TAU * i as f32 / n as f32;
        mesh.colored_vertex(c + radius * vec2(a.cos(), a.sin()), Color32::TRANSPARENT);
    }
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(mesh));
}

pub fn shadow(p: &Painter, rect: Rect, radius: f32, blur: u8, dy: i8, strength: u8) {
    let s = epaint::Shadow { offset: [0, dy], blur, spread: 0, color: Color32::from_black_alpha(strength) };
    p.add(s.as_shape(rect, CornerRadius::same(radius as u8)));
}

/// A place sunk into the ground: dark, shaded under its upper edge, with light caught on the
/// lower one.
pub fn well(p: &Painter, rect: Rect, radius: f32) {
    // The lip below catches the light.
    p.rect_stroke(rect.translate(vec2(0.0, 1.0)), CornerRadius::same(radius as u8), stroke(1.0, alpha(ICE, 0.16)), StrokeKind::Outside);
    gradient(p, rect, radius, WELL_TOP, WELL_BOTTOM);
    // The upper edge throws a shadow inwards.
    let inner = p.with_clip_rect(rect);
    for (i, a) in [0.42, 0.26, 0.15, 0.08, 0.03].into_iter().enumerate() {
        let y = rect.top() + i as f32 + 0.5;
        inner.line_segment([pos2(rect.left() + radius * 0.4, y), pos2(rect.right() - radius * 0.4, y)], stroke(1.0, Color32::from_black_alpha((a * 255.0) as u8)));
    }
    p.rect_stroke(rect, CornerRadius::same(radius as u8), stroke(1.0, rgb(4, 8, 52)), StrokeKind::Inside);
}

/// A panel resting on the ground: a shade lighter, with a hairline round it.
pub fn panel(p: &Painter, rect: Rect) {
    shadow(p, rect, 12.0, 14, 5, 46);
    gradient(p, rect, 12.0, alpha(ICE, 0.075), alpha(ICE, 0.02));
    p.rect_stroke(rect, CornerRadius::same(12), stroke(1.0, alpha(ICE, 0.13)), StrokeKind::Inside);
    // Light along the top edge.
    p.line_segment([pos2(rect.left() + 12.0, rect.top() + 0.5), pos2(rect.right() - 12.0, rect.top() + 0.5)], stroke(1.0, alpha(ICE, 0.22)));
}

/// A tile laid over the whole window: the grain of ground pigment, and here and there a fleck
/// of pyrite.
pub fn grain() -> ColorImage {
    const N: usize = 192;
    let mut image = ColorImage::new([N, N], Color32::TRANSPARENT);
    let mut seed = 0x9e3779b9u32;
    for px in image.pixels.iter_mut() {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let r = (seed >> 8) & 0xffff;
        *px = if r < 5 {
            Color32::from_rgba_unmultiplied(255, 214, 120, 60)
        } else if r < 5000 {
            Color32::from_rgba_unmultiplied(220, 228, 255, (1 + r % 5) as u8)
        } else if r < 16000 {
            Color32::from_black_alpha((2 + r % 8) as u8)
        } else {
            Color32::TRANSPARENT
        };
    }
    image
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_static(bytes)));
    };
    add("geist", include_bytes!("../../assets/fonts/Geist-Regular.ttf"));
    add("geist-semibold", include_bytes!("../../assets/fonts/Geist-SemiBold.ttf"));
    add("geist-mono", include_bytes!("../../assets/fonts/GeistMono-Medium.ttf"));
    add("syne", include_bytes!("../../assets/fonts/Syne-ExtraBold.ttf"));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "geist".to_owned());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "geist-mono".to_owned());
    fonts.families.insert(FontFamily::Name("semibold".into()), vec!["geist-semibold".to_owned()]);
    fonts.families.insert(FontFamily::Name("display".into()), vec!["syne".to_owned()]);
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = GROUND_BOTTOM;
    v.window_fill = WELL_BOTTOM;
    v.override_text_color = Some(ICE);
    ctx.set_visuals(v);
}
