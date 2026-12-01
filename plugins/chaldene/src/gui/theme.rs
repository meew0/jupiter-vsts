//! Colours, type and the small drawing helpers everything else is built from.

use std::sync::Arc;

use nih_plug_egui::egui::text::{LayoutJob, TextFormat};
use nih_plug_egui::egui::{self, Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Stroke};

use crate::params::Mode;

pub use jupiter_common::gui::{alpha, mix, text};

pub const BG: Color32 = Color32::from_rgb(8, 10, 16);
pub const BG_RAISED: Color32 = Color32::from_rgb(13, 16, 25);
pub const LINE: Color32 = Color32::from_rgb(34, 40, 56);
pub const LINE_SOFT: Color32 = Color32::from_rgb(22, 27, 39);
pub const TEXT: Color32 = Color32::from_rgb(232, 227, 214);
pub const TEXT_DIM: Color32 = Color32::from_rgb(122, 130, 152);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(70, 78, 98);
pub const BAD: Color32 = Color32::from_rgb(236, 110, 110);

/// One colour per layer: amber, sea-green, rose, periwinkle.
pub const LAYER: [Color32; 4] = [
    Color32::from_rgb(244, 186, 104),
    Color32::from_rgb(98, 214, 196),
    Color32::from_rgb(240, 128, 170),
    Color32::from_rgb(142, 166, 255),
];
pub const LAYER_NAME: [&str; 4] = ["A", "B", "C", "D"];

pub fn mode_colour(mode: Mode) -> Color32 {
    match mode {
        Mode::Static => Color32::from_rgb(236, 208, 150),
        Mode::Orbit => Color32::from_rgb(242, 150, 116),
        Mode::Path => Color32::from_rgb(120, 208, 222),
        Mode::Drift => Color32::from_rgb(176, 152, 246),
    }
}

/// A colour that adds light to whatever is under it instead of covering it.
pub fn glow(c: Color32, strength: f32) -> Color32 {
    let s = strength.clamp(0.0, 1.0);
    Color32::from_rgba_premultiplied((c.r() as f32 * s) as u8, (c.g() as f32 * s) as u8, (c.b() as f32 * s) as u8, 0)
}

pub fn stroke(w: f32, c: Color32) -> Stroke {
    Stroke::new(w, c)
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

/// All text other than the title is drawn this much larger than the sizes written in the code.
pub const TEXT_SCALE: f32 = 1.14;

pub fn body(size: f32) -> FontId {
    FontId::new(size * TEXT_SCALE, FontFamily::Proportional)
}

pub fn body_medium(size: f32) -> FontId {
    FontId::new(size * TEXT_SCALE, FontFamily::Name("medium".into()))
}

/// Width of a `caps` label, without drawing it.
pub fn caps_width(p: &Painter, s: &str, size: f32) -> f32 {
    let spacing = size * 0.16;
    let job = LayoutJob::single_section(s.to_uppercase(), TextFormat { font_id: body(size), extra_letter_spacing: spacing, ..Default::default() });
    (p.layout_job(job).size().x - spacing).max(0.0)
}

/// Small capitals label, the voice used for all control names.
pub fn caps(p: &Painter, pos: Pos2, align: Align2, s: &str, size: f32, color: Color32) -> Rect {
    text(p, pos, align, &s.to_uppercase(), body(size), color, size * 0.16)
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_static(bytes)));
    };
    add("nunito", include_bytes!("../../assets/Nunito-Regular.ttf"));
    add("nunito-semibold", include_bytes!("../../assets/Nunito-SemiBold.ttf"));
    add("instrument-serif", include_bytes!("../../assets/InstrumentSerif-Regular.ttf"));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "nunito".to_owned());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "nunito".to_owned());
    fonts.families.insert(FontFamily::Name("medium".into()), vec!["nunito-semibold".to_owned()]);
    fonts.families.insert(FontFamily::Name("display".into()), vec!["instrument-serif".to_owned(), "nunito".to_owned()]);
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG_RAISED;
    v.window_stroke = stroke(1.0, LINE);
    v.widgets.noninteractive.fg_stroke.color = TEXT;
    v.widgets.inactive.fg_stroke.color = TEXT;
    ctx.set_visuals(v);
}

/// Note name (middle C written as C3) and the offset from it in cents.
pub fn note_parts(note: f32) -> (String, i32) {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let n = note.round();
    let cents = ((note - n) * 100.0).round() as i32;
    (format!("{}{}", NAMES[(n as i32).rem_euclid(12) as usize], (n as i32).div_euclid(12) - 2), cents)
}
