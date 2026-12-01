//! Paper, inks and type. The editor is drawn like a printed chart: warm paper, black ink for
//! structure, vermilion for whatever is set or sounding on a landing note, blue for the rest.

use std::sync::Arc;

use nih_plug_egui::egui::text::{LayoutJob, TextFormat};
use nih_plug_egui::egui::{self, Align2, Color32, ColorImage, FontFamily, FontId, Painter, Pos2, Rect, Stroke};

pub use jupiter_common::gui::{alpha, mix, text};

pub const PAPER: Color32 = Color32::from_rgb(235, 228, 210);
pub const PAPER_LIGHT: Color32 = Color32::from_rgb(244, 239, 224);
pub const INK: Color32 = Color32::from_rgb(30, 27, 24);
pub const INK_SOFT: Color32 = Color32::from_rgb(92, 86, 76);
pub const INK_FAINT: Color32 = Color32::from_rgb(150, 142, 126);
pub const RULE: Color32 = Color32::from_rgb(190, 181, 158);
pub const RULE_SOFT: Color32 = Color32::from_rgb(211, 203, 182);
pub const RED: Color32 = Color32::from_rgb(207, 64, 40);
pub const BLUE: Color32 = Color32::from_rgb(44, 78, 128);
pub const GRAPHITE: Color32 = Color32::from_rgb(72, 68, 64);

pub fn stroke(w: f32, c: Color32) -> Stroke {
    Stroke::new(w, c)
}

/// All type is set this much larger than the sizes written in the code.
const TYPE_SCALE: f32 = 1.1;

pub fn body(size: f32) -> FontId {
    FontId::new(size * TYPE_SCALE, FontFamily::Proportional)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size * TYPE_SCALE, FontFamily::Name("medium".into()))
}

pub fn italic(size: f32) -> FontId {
    FontId::new(size * TYPE_SCALE, FontFamily::Name("italic".into()))
}

pub fn small_caps(size: f32) -> FontId {
    FontId::new(size * TYPE_SCALE, FontFamily::Name("caps".into()))
}

/// One line of text that ends in an ellipsis if it would run past `width`.
pub fn line(p: &Painter, pos: Pos2, s: &str, font: FontId, color: Color32, width: f32) {
    let mut job = LayoutJob::single_section(s.to_owned(), TextFormat { font_id: font, color, ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 1, break_anywhere: false, overflow_character: Some('…') };
    let galley = p.layout_job(job);
    let rect = Align2::LEFT_CENTER.anchor_size(pos, galley.size());
    p.galley(rect.min, galley, color);
}

/// The width a text takes, without drawing it.
pub fn width_of(p: &Painter, s: &str, font: FontId) -> f32 {
    p.layout_no_wrap(s.to_owned(), font, Color32::BLACK).size().x
}

const CAPS_SPACING: f32 = 0.09;

/// Width of a `caps` label, without drawing it.
pub fn caps_width(p: &Painter, s: &str, size: f32) -> f32 {
    let spacing = size * CAPS_SPACING;
    let job = LayoutJob::single_section(s.to_lowercase(), TextFormat { font_id: small_caps(size), extra_letter_spacing: spacing, ..Default::default() });
    (p.layout_job(job).size().x - spacing).max(0.0)
}

/// Letterspaced small capitals, the voice used for all control names.
pub fn caps(p: &Painter, pos: Pos2, align: Align2, s: &str, size: f32, color: Color32) -> Rect {
    text(p, pos, align, &s.to_lowercase(), small_caps(size), color, size * CAPS_SPACING)
}

/// A tile of faint specks, laid over the whole window to give the paper some tooth.
pub fn grain() -> ColorImage {
    const N: usize = 128;
    let mut image = ColorImage::new([N, N], Color32::TRANSPARENT);
    let mut seed = 0x9e3779b9u32;
    for px in image.pixels.iter_mut() {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let r = (seed >> 8) & 0xff;
        // Mostly nothing; now and then a darker fibre.
        *px = if r < 36 { Color32::from_rgba_unmultiplied(80, 66, 40, (2 + r / 7) as u8) } else { Color32::TRANSPARENT };
    }
    image
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_static(bytes)));
    };
    add("spectral", include_bytes!("../../assets/Spectral-Regular.ttf"));
    add("spectral-medium", include_bytes!("../../assets/Spectral-Medium.ttf"));
    add("spectral-italic", include_bytes!("../../assets/Spectral-Italic.ttf"));
    add("spectral-sc", include_bytes!("../../assets/SpectralSC-Medium.ttf"));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "spectral".to_owned());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "spectral".to_owned());
    fonts.families.insert(FontFamily::Name("medium".into()), vec!["spectral-medium".to_owned()]);
    fonts.families.insert(FontFamily::Name("italic".into()), vec!["spectral-italic".to_owned()]);
    fonts.families.insert(FontFamily::Name("caps".into()), vec!["spectral-sc".to_owned()]);
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::light();
    v.panel_fill = PAPER;
    v.window_fill = PAPER_LIGHT;
    v.window_stroke = stroke(1.0, INK);
    ctx.set_visuals(v);
}
