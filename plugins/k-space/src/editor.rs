//! The control panel: a white scanner housing with a picture of the machine, the sequence
//! selector, an acquisition monitor, and tabs for the protocol, the mixer and the room.

mod kit;
mod presets;

use crate::engine::seq::{self, Seq, N_SEQ};
use crate::engine::{Shared, SCOPE_LEN};
use crate::params::*;
use kit::*;
use nih_plug::prelude::*;
use nih_plug_egui::create_egui_editor;
use nih_plug_egui::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
    TextureHandle, Ui,
};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub const WIDTH: u32 = 1240;
pub const HEIGHT: u32 = 800;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Protocol,
    Mixer,
    Room,
}

struct State {
    span: usize,
    tab: Tab,
    scanners: Vec<TextureHandle>,
    /// The wordmark, at one, two and three pixels to the point.
    logo: Vec<TextureHandle>,
    /// The slice settings as last seen, and until when (in egui time) the slice overlay shows.
    slice_seen: Option<[i32; 7]>,
    overlay_until: f64,
    preset_open: bool,
    preset_name: String,
    /// The user's presets, read when the list opens.
    user_presets: Vec<(String, std::path::PathBuf)>,
    /// The name being typed for a preset to save, while it is being typed.
    save_name: Option<String>,
    /// The user preset whose delete button has been clicked once.
    delete_armed: Option<usize>,
    /// What went wrong with the last save or load.
    preset_note: String,
    demo: Option<String>,
}

const SPANS: [(f32, &str); 4] = [(0.05, "50 ms"), (0.25, "250 ms"), (1.0, "1 s"), (2.5, "2.5 s")];

/// The rendered scanners, in the order of the bore parameter, with where the isocentre, the
/// tips of 40 cm long X, Y and Z axes and the cold head are in each picture (see
/// `assets/render/scanners.py`, which prints these).
struct Scanner {
    png: &'static [u8],
    iso: [f32; 2],
    axes: [[f32; 2]; 3],
    coldhead: [f32; 2],
}

const SCANNERS: [Scanner; 5] = [
    Scanner {
        png: include_bytes!("../assets/scanner_closed.png"),
        iso: [0.4324, 0.5248],
        axes: [[0.4824, 0.5254], [0.4327, 0.455], [0.405, 0.5256]],
        coldhead: [0.471, 0.2847],
    },
    Scanner {
        png: include_bytes!("../assets/scanner_wide.png"),
        iso: [0.4297, 0.5194],
        axes: [[0.4804, 0.52], [0.43, 0.4479], [0.4011, 0.5202]],
        coldhead: [0.4639, 0.304],
    },
    Scanner {
        png: include_bytes!("../assets/scanner_short.png"),
        iso: [0.4232, 0.5058],
        axes: [[0.4779, 0.5075], [0.4236, 0.4285], [0.3924, 0.508]],
        coldhead: [0.4587, 0.2603],
    },
    Scanner {
        png: include_bytes!("../assets/scanner_head.png"),
        iso: [0.3872, 0.4822],
        axes: [[0.4429, 0.4846], [0.3875, 0.405], [0.3579, 0.485]],
        coldhead: [0.4153, 0.2791],
    },
    Scanner {
        png: include_bytes!("../assets/scanner_open.png"),
        iso: [0.4159, 0.5043],
        axes: [[0.4681, 0.5043], [0.4159, 0.4302], [0.3862, 0.5043]],
        coldhead: [0.4558, 0.3246],
    },
];

/// The wordmark: lettering drawn by hand on an extended Barlow that `assets/logo/extend.py`
/// derives, rendered by `assets/logo/raster.py` for displays of one, two and three pixels to
/// the point, as white with the letters in the alpha channel.
const LOGO: [&[u8]; 3] = [
    include_bytes!("../assets/logo/k-space@1x.png"),
    include_bytes!("../assets/logo/k-space@2x.png"),
    include_bytes!("../assets/logo/k-space@3x.png"),
];
/// Its height on the panel, in points. The pictures are made for exactly this.
const LOGO_HEIGHT: f32 = 20.0;

const BORE_NAMES: [(&str, &str); 5] = [
    ("Closed bore, 60 cm", "A compact, stiff whole body magnet: most energy between 600 Hz and 2 kHz"),
    ("Wide bore, 70 cm", "A larger, thinner shell with lower and denser resonances"),
    ("Short bore", "A short magnet with heavy covers: low-mid body and a tonal peak around 1 kHz"),
    ("Head-only, UHF", "A small, very stiff head gradient insert: high, sharp, metallic"),
    ("Open, low field", "Big flat pole plates: low and damped, more knock than buzz"),
];

fn load_png(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let size = [info.width as usize, info.height as usize];
    let image = match info.color_type {
        png::ColorType::Rgb => egui::ColorImage::from_rgb(size, &buf[..info.buffer_size()]),
        png::ColorType::Rgba => egui::ColorImage::from_rgba_unmultiplied(size, &buf[..info.buffer_size()]),
        _ => return None,
    };
    Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
}

/// Frames drawn so far, for the reopening test.
pub static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn create(params: Arc<KSpaceParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    create_egui_editor(
        params.editor_state.clone(),
        State {
            span: 1,
            tab: Tab::Protocol,
            scanners: Vec::new(),
            logo: Vec::new(),
            slice_seen: None,
            overlay_until: 0.0,
            preset_open: false,
            preset_name: String::new(),
            user_presets: Vec::new(),
            save_name: None,
            delete_armed: None,
            preset_note: String::new(),
            demo: std::env::var("KSPACE_DEMO").ok(),
        },
        |ctx, state| {
            install_fonts(ctx);
            install_style(ctx);
            state.scanners =
                SCANNERS.iter().enumerate().filter_map(|(i, s)| load_png(ctx, &format!("scanner{i}"), s.png)).collect();
            state.logo = LOGO.iter().enumerate().filter_map(|(i, png)| load_png(ctx, &format!("logo{i}"), png)).collect();
        },
        move |ctx, setter, state| {
            FRAMES.fetch_add(1, Ordering::Relaxed);
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(CHASSIS_BOTTOM))
                .show(ctx, |ui| draw(ui, setter, &params, &shared, state));
            // The monitor is live.
            ctx.request_repaint();
        },
    )
}

// ---------------------------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------------------------

fn draw(ui: &mut Ui, setter: &ParamSetter, params: &KSpaceParams, shared: &Shared, state: &mut State) {
    // KSPACE_DEMO="tab seq bore [presets-open span overlay plane tilt+90]" sets up a view on
    // the first frame, for screenshots.
    if let Some(demo) = state.demo.take() {
        let n: Vec<usize> = demo.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
        if let [tab, seq, bore, ref rest @ ..] = n[..] {
            state.preset_open = rest.first() == Some(&1);
            state.user_presets = presets::user_presets();
            state.span = rest.get(1).copied().unwrap_or(1).min(SPANS.len() - 1);
            if rest.get(2) == Some(&1) {
                state.overlay_until = f64::MAX;
            }
            state.tab = [Tab::Protocol, Tab::Mixer, Tab::Room][tab.min(2)];
            set_norm(setter, &params.seq, seq as f32 / (N_SEQ - 1) as f32);
            set_norm(setter, &params.bore, bore as f32 / 4.0);
            if let Some(&plane) = rest.get(3) {
                set_norm(setter, &params.plane, plane.min(2) as f32 / 2.0);
            }
            if let Some(&tilt) = rest.get(4) {
                set_norm(setter, &params.tilt, tilt.min(180) as f32 / 180.0);
            }
        }
    }
    let seq = Seq::from_index(params.seq.value().to_index());
    let (w, h) = (WIDTH as f32, HEIGHT as f32);
    let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
    plate(ui.painter(), full, 0.0, CHASSIS_TOP, CHASSIS_BOTTOM, CHASSIS_BOTTOM);


    let (m, top, bottom) = (14.0, 68.0, h - 14.0);
    let left = Rect::from_min_max(pos2(m, top), pos2(m + 372.0, bottom));
    let middle = Rect::from_min_max(pos2(left.right() + 12.0, top), pos2(left.right() + 12.0 + 236.0, bottom));
    let right = Rect::from_min_max(pos2(middle.right() + 12.0, top), pos2(w - m, bottom));

    // Left: the machine.
    let picture_h = (left.width() * 640.0 / 744.0).round();
    let scanner = Rect::from_min_size(left.min, vec2(left.width(), picture_h + 46.0));
    scanner_card(ui, setter, params, shared, state, scanner, picture_h, seq);
    hardware_card(ui, setter, params, Rect::from_min_max(pos2(left.left(), scanner.bottom() + 10.0), left.max), seq);

    // Middle: what it plays.
    sequence_card(ui, setter, params, shared, middle, seq);

    // Right: the monitor, and the tabs.
    let monitor = Rect::from_min_size(right.min, vec2(right.width(), 286.0));
    monitor_panel(ui, setter, params, shared, state, monitor, seq);
    let tabs = Rect::from_min_max(pos2(right.left(), monitor.bottom() + 10.0), right.max);
    tab_panel(ui, setter, params, state, tabs, seq);

    // Last, so the preset list can open over everything else.
    header(ui, setter, params, shared, state, Rect::from_min_size(pos2(0.0, 0.0), vec2(w, 58.0)));
}

/// The drop-down under the preset display: the factory presets, the user's own, and at the
/// bottom the keys to save the current settings and to get at the files.
fn preset_list(ui: &mut Ui, setter: &ParamSetter, params: &KSpaceParams, state: &mut State, field: Rect) {
    #[derive(Clone, Copy)]
    enum Row {
        Factory(usize),
        Heading,
        User(usize),
    }
    let mut rows: Vec<Row> = (0..presets::FACTORY.len()).map(Row::Factory).collect();
    if !state.user_presets.is_empty() {
        rows.push(Row::Heading);
        rows.extend((0..state.user_presets.len()).map(Row::User));
    }
    let (row_h, foot_h) = (25.0, if state.preset_note.is_empty() { 42.0 } else { 60.0 });
    let width = field.width().max(280.0);
    // A long list scrolls instead of running off the panel.
    let rows_h = (row_h * rows.len() as f32).min(HEIGHT as f32 - field.bottom() - foot_h - 30.0);
    let list = Rect::from_min_size(field.left_bottom() + vec2(0.0, 4.0), vec2(width, rows_h + foot_h + 10.0));
    let typing = state.save_name.is_some();
    // Escape leaves the name field first, and the list after that.
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let mut close = escape && !typing;
    if escape && typing {
        state.save_name = None;
    }
    let mut load: Option<(String, String)> = None;
    let mut reread = false;

    egui::Area::new(egui::Id::new("kspace-preset-list")).order(egui::Order::Foreground).fixed_pos(list.min).show(ui.ctx(), |ui| {
        let (_, _) = ui.allocate_exact_size(list.size(), Sense::hover());
        let p = ui.painter().clone();
        shadow(&p, list, 8.0, 18, 5, 70);
        plate(&p, list, 8.0, rgb(252, 253, 254), rgb(244, 246, 248), CARD_EDGE);

        let scroll = Rect::from_min_size(list.min + vec2(5.0, 5.0), vec2(list.width() - 10.0, rows_h));
        ui.scope_builder(egui::UiBuilder::new().max_rect(scroll), |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(rows_h).show(ui, |ui| {
                for row in rows.iter().copied() {
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                    let p = ui.painter();
                    let name = match row {
                        Row::Factory(i) => presets::FACTORY[i].0,
                        Row::User(i) => state.user_presets[i].0.as_str(),
                        Row::Heading => {
                            p.line_segment([rect.left_center() + vec2(78.0, 1.0), rect.right_center() + vec2(-6.0, 1.0)], Stroke::new(1.0_f32, rgb(222, 227, 232)));
                            caption(p, rect.left_center() + vec2(8.0, 1.0), Align2::LEFT_CENTER, "YOUR PRESETS", INK_DIM);
                            continue;
                        }
                    };
                    // A user preset has a key at its right end that deletes it, at the second click.
                    let cross = Rect::from_min_max(pos2(rect.right() - 62.0, rect.top() + 2.0), pos2(rect.right() - 2.0, rect.bottom() - 2.0));
                    let user = if let Row::User(i) = row { Some(i) } else { None };
                    let armed = user.is_some() && state.delete_armed == user;
                    let on_cross = user.is_some() && resp.hover_pos().is_some_and(|q| q.x >= if armed { cross.left() } else { cross.right() - 22.0 });
                    let lit = resp.hovered() && !on_cross;
                    let current = state.preset_name == name;
                    if lit {
                        plate(p, rect.shrink2(vec2(0.0, 1.0)), 4.0, mix(TEAL, Color32::WHITE, 0.12), mix(TEAL, INK, 0.08), mix(TEAL, INK, 0.25));
                    } else if resp.hovered() {
                        p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), CornerRadius::same(4), rgb(236, 239, 243));
                    }
                    let ink = if lit { Color32::WHITE } else if current { TEAL_DARK } else { INK };
                    if current && !lit {
                        p.circle_filled(rect.left_center() + vec2(8.0, 0.0), 2.5, TEAL);
                    }
                    text(p, rect.left_center() + vec2(18.0, -0.5), Align2::LEFT_CENTER, name, regular(13.0), ink, 0.1);
                    if let Some(i) = user {
                        let red = rgb(196, 62, 48);
                        if armed {
                            p.rect_filled(cross, CornerRadius::same(4), if on_cross { red } else { mix(red, Color32::WHITE, 0.25) });
                            caption(p, cross.center(), Align2::CENTER_CENTER, "DELETE?", Color32::WHITE);
                        } else if resp.hovered() {
                            let c = pos2(cross.right() - 11.0, cross.center().y);
                            let ink = if on_cross { red } else if lit { Color32::WHITE } else { INK_DIM };
                            for d in [vec2(3.5, 3.5), vec2(3.5, -3.5)] {
                                p.line_segment([c - d, c + d], Stroke::new(1.6_f32, ink));
                            }
                        }
                        if resp.clicked() && on_cross {
                            if armed {
                                if let Err(e) = std::fs::remove_file(&state.user_presets[i].1) {
                                    state.preset_note = format!("Cannot delete: {e}");
                                }
                                state.delete_armed = None;
                                reread = true;
                            } else {
                                state.delete_armed = Some(i);
                            }
                            continue;
                        }
                    }
                    if resp.clicked() {
                        match row {
                            Row::Factory(i) => load = Some((name.to_owned(), presets::FACTORY[i].1.to_owned())),
                            Row::User(i) => match std::fs::read_to_string(&state.user_presets[i].1) {
                                Ok(text) => load = Some((name.to_owned(), text)),
                                Err(e) => state.preset_note = format!("Cannot read it: {e}"),
                            },
                            Row::Heading => {}
                        }
                    }
                }
            });
        });

        // The foot: two keys, or the name field while a preset is being saved.
        let p = ui.painter().clone();
        let foot = Rect::from_min_max(pos2(list.left() + 8.0, scroll.bottom() + 5.0), list.max - vec2(8.0, 6.0));
        p.line_segment([pos2(list.left() + 1.0, foot.top()), pos2(list.right() - 1.0, foot.top())], Stroke::new(1.0_f32, rgb(222, 227, 232)));
        let line = Rect::from_min_size(foot.min + vec2(0.0, 8.0), vec2(foot.width(), 26.0));
        if !state.preset_note.is_empty() {
            text(&p, pos2(line.left() + 2.0, line.bottom() + 11.0), Align2::LEFT_CENTER, &state.preset_note, regular(12.0), rgb(176, 58, 46), 0.0);
        }
        let key = |ui: &mut Ui, rect: Rect, id: &str, label: &str, strong: bool, tip: &str| {
            let resp = ui.interact(rect, egui::Id::new(("kspace-preset-key", id)), Sense::click());
            let (hovered, clicked) = (resp.hovered(), resp.clicked());
            if !tip.is_empty() {
                resp.on_hover_text(tip);
            }
            let p = ui.painter();
            if strong {
                plate(p, rect, 5.0, mix(TEAL, Color32::WHITE, if hovered { 0.2 } else { 0.08 }), mix(TEAL, INK, 0.1), mix(TEAL, INK, 0.3));
            } else {
                plate(p, rect, 5.0, if hovered { Color32::WHITE } else { rgb(246, 247, 249) }, rgb(226, 230, 235), if hovered { rgb(150, 160, 171) } else { rgb(176, 184, 193) });
            }
            caption(p, rect.center(), Align2::CENTER_CENTER, label, if strong { Color32::WHITE } else { INK_SOFT });
            clicked
        };
        if let Some(name) = &mut state.save_name {
            let exists = presets::user_path(name).is_some_and(|path| path.exists());
            let key_w = if exists { 74.0 } else { 58.0 };
            let entry = Rect::from_min_max(line.min, pos2(line.right() - key_w - 6.0, line.bottom()));
            recess(&p, entry, 5.0);
            p.rect_filled(entry.shrink(2.0), CornerRadius::same(3), Color32::WHITE);
            let edit = egui::TextEdit::singleline(name)
                .id(egui::Id::new("kspace-preset-name"))
                .frame(false)
                .hint_text(egui::RichText::new("Name of the preset").color(INK_DIM))
                .font(regular(13.0))
                .text_color(INK)
                .char_limit(60);
            let resp = ui.put(entry.shrink2(vec2(8.0, 3.0)), edit);
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !resp.has_focus() && !resp.lost_focus() {
                resp.request_focus();
            }
            let go = key(ui, Rect::from_min_max(pos2(entry.right() + 6.0, line.top()), line.max), "save", if exists { "REPLACE" } else { "SAVE" }, true, "");
            if go || enter {
                match presets::save(params, name) {
                    Ok(saved) => {
                        state.preset_name = saved;
                        state.preset_note.clear();
                        state.save_name = None;
                        reread = true;
                    }
                    Err(e) => state.preset_note = e,
                }
            }
        } else {
            let half = 0.5 * (line.width() - 6.0);
            if key(ui, Rect::from_min_size(line.min, vec2(half, line.height())), "save-as", "SAVE AS...", false, "Save the current settings as a preset of your own") {
                // Start from the name on display, if it is one of the user's own.
                let own = state.user_presets.iter().any(|(n, _)| *n == state.preset_name);
                state.save_name = Some(if own { state.preset_name.clone() } else { String::new() });
                state.delete_armed = None;
                state.preset_note.clear();
            }
            let folder = presets::user_dir();
            let tip = folder.as_ref().map(|d| d.display().to_string()).unwrap_or_default();
            if key(ui, Rect::from_min_size(line.min + vec2(half + 6.0, 0.0), vec2(half, line.height())), "folder", "OPEN FOLDER", false, &tip) {
                match &folder {
                    Some(dir) => presets::reveal(dir),
                    None => state.preset_note = "There is no home folder to keep presets in".to_owned(),
                }
            }
        }
    });

    if let Some((name, text)) = load {
        let unread = presets::apply(params, setter, &text);
        state.preset_note = if unread > 0 { format!("{unread} lines of it could not be read") } else { String::new() };
        state.preset_name = name;
        close = unread == 0;
    }
    if reread {
        state.user_presets = presets::user_presets();
    }
    // A click anywhere else closes the list.
    let outside = ui.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|q| !list.contains(q) && !field.contains(q)));
    if close || outside {
        state.preset_open = false;
        state.save_name = None;
        state.delete_armed = None;
    }
}

fn header(ui: &mut Ui, setter: &ParamSetter, params: &KSpaceParams, shared: &Shared, state: &mut State, rect: Rect) {
    let p = ui.painter().clone();
    plate(&p, rect, 0.0, rgb(250, 251, 252), rgb(236, 239, 242), rgb(236, 239, 242));
    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0_f32, CARD_EDGE));
    let cy = rect.center().y;

    // The badge.
    p.rect_filled(Rect::from_min_size(pos2(18.0, cy - 13.0), vec2(4.0, 26.0)), CornerRadius::same(2), TEAL);
    // The picture made for this display's pixel density, on whole pixels so that it stays as
    // sharp as it was rendered.
    let ppp = ui.ctx().pixels_per_point();
    let mut logo_w = 165.0;
    if let Some(tex) = state.logo.get((ppp.ceil() as usize).clamp(1, 3) - 1).or(state.logo.last()) {
        let [w, h] = tex.size();
        logo_w = (w as f32 * LOGO_HEIGHT / h as f32 * ppp).round() / ppp;
        let snap = |v: f32| (v * ppp).round() / ppp;
        let at = Rect::from_min_size(pos2(32.0, snap(cy - 5.0 - 0.5 * LOGO_HEIGHT)), vec2(logo_w, LOGO_HEIGHT));
        p.image(tex.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), INK);
    }
    // The line under it is spaced out to the same width.
    let sub = "MR ACOUSTIC SYNTHESIZER";
    let natural = {
        let job = egui::text::LayoutJob::simple_singleline(sub.to_owned(), condensed(10.5), INK_DIM);
        p.layout_job(job).size().x
    };
    let spacing = ((logo_w - 1.0 - natural) / (sub.chars().count() - 1) as f32).max(0.5);
    text(&p, pos2(32.5, cy + 13.0), Align2::LEFT_CENTER, sub, condensed(10.5), INK_DIM, spacing);

    // Presets: a display with a drop-down list.
    caption(&p, pos2(292.0, cy), Align2::RIGHT_CENTER, "PRESET", INK_DIM);
    let field = Rect::from_min_size(pos2(300.0, cy - 14.0), vec2(236.0, 28.0));
    let resp = ui.interact(field, egui::Id::new("kspace-preset"), Sense::click());
    if resp.clicked() {
        state.preset_open = !state.preset_open;
        state.user_presets = presets::user_presets();
        state.save_name = None;
        state.delete_armed = None;
        state.preset_note.clear();
    }
    let hovered = resp.hovered();
    recess(&p, field, 6.0);
    let window = field.shrink(2.5);
    plate(&p, window, 4.0, rgb(252, 253, 254), rgb(236, 239, 243), if hovered || state.preset_open { TEAL } else { rgb(168, 177, 187) });
    let shown = if state.preset_name.is_empty() { "Select a preset" } else { &state.preset_name };
    text(&p, window.left_center() + vec2(11.0, -0.5), Align2::LEFT_CENTER, shown, regular(13.0), if state.preset_name.is_empty() { INK_DIM } else { INK }, 0.1);
    let c = window.right_center() - vec2(14.0, 0.0);
    let d = if state.preset_open { -1.0 } else { 1.0 };
    p.add(Shape::line(vec![c + vec2(-4.5, -2.0 * d), c + vec2(0.0, 2.5 * d), c + vec2(4.5, -2.0 * d)], Stroke::new(1.8_f32, if hovered { TEAL_DARK } else { INK_SOFT })));
    if state.preset_open {
        preset_list(ui, setter, params, state, field);
    }
    // While a name is being typed the window needs the keys the host would keep for itself:
    // Bitwig starts and stops on Space.
    baseview::set_wants_keyboard(state.preset_open && state.save_name.is_some());

    // Output: level meter and gain.
    let right = rect.right() - 14.0;
    let one_shot = params.one_shot.value();
    let scanning = shared.voices.load(Ordering::Relaxed) > 0;
    let gate = shared.gui_gate.load(Ordering::Relaxed);
    let scan = Rect::from_min_size(pos2(right - 112.0, cy - 17.0), vec2(112.0, 34.0));
    scan_key(ui, scan, gate, scanning, one_shot, shared);

    let meter = Rect::from_min_size(pos2(scan.left() - 190.0, cy - 5.0), vec2(150.0, 10.0));
    let peak = f32::from_bits(shared.peak.load(Ordering::Relaxed));
    let db = 20.0 * peak.max(1e-6).log10();
    let lit = (((db + 42.0) / 42.0).clamp(0.0, 1.0) * 24.0).round() as usize;
    recess(&p, meter.expand(3.0), 4.0);
    for i in 0..24 {
        let seg = Rect::from_min_size(meter.left_top() + vec2(i as f32 * 6.25 + 0.5, 0.0), vec2(4.75, meter.height()));
        let color = if i >= 22 { rgb(232, 76, 61) } else if i >= 18 { AMBER } else { GREEN };
        p.rect_filled(seg, CornerRadius::same(1), if i < lit { color } else { rgb(186, 194, 203) });
    }
    caption(&p, pos2(meter.left() - 10.0, cy), Align2::RIGHT_CENTER, "OUT", INK_DIM);

    // A small trim knob for the output level, without the usual caption above it.
    let c = pos2(meter.left() - 150.0, cy);
    mini_knob(ui, setter, &params.gain, c, "OUTPUT");
}

/// A compact knob with its name and value to the right, for the header.
fn mini_knob<P: Param>(ui: &Ui, setter: &ParamSetter, param: &P, c: Pos2, name: &str) {
    let r = 13.0;
    let id = egui::Id::new(("kspace-mini", param.name()));
    let resp = ui.interact(Rect::from_center_size(c + vec2(30.0, 0.0), vec2(96.0, 34.0)), id, Sense::click_and_drag());
    if resp.drag_started() {
        setter.begin_set_parameter(param);
        ui.memory_mut(|m| m.data.insert_temp(id, param.unmodulated_normalized_value()));
    }
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.12 } else { 1.0 };
        let d = resp.drag_delta();
        let v: f32 = ui.memory(|m| m.data.get_temp(id)).unwrap_or(0.5);
        let v = (v + (0.25 * d.x - d.y) / 190.0 * fine).clamp(0.0, 1.0);
        ui.memory_mut(|m| m.data.insert_temp(id, v));
        setter.set_parameter_normalized(param, v);
    }
    if resp.drag_stopped() {
        setter.end_set_parameter(param);
    }
    if resp.double_clicked() {
        set_norm(setter, param, param.default_normalized_value());
    }
    let p = ui.painter();
    let v = param.unmodulated_normalized_value();
    let (a0, a1) = (0.75 * std::f32::consts::PI, 2.25 * std::f32::consts::PI);
    let av = a0 + (a1 - a0) * v;
    p.add(Shape::line(arc(c, r + 4.5, a0, a1), Stroke::new(3.0_f32, GROOVE)));
    p.add(Shape::line(arc(c, r + 4.5, a0, av), Stroke::new(2.2_f32, TEAL)));
    halo(p, c + vec2(0.0, 2.5), 0.8 * r, r + 4.0, Color32::from_black_alpha(64));
    disc(p, c, r, Color32::WHITE, rgb(176, 184, 193), rgb(150, 159, 169));
    disc(p, c, r - 2.2, rgb(238, 241, 244), rgb(216, 221, 227), rgb(205, 211, 218));
    let dir = vec2(av.cos(), av.sin());
    p.line_segment([c + dir * 4.0, c + dir * (r - 3.5)], Stroke::new(2.2_f32, TEAL_DARK));
    caption(p, c + vec2(r + 12.0, -7.0), Align2::LEFT_CENTER, name, INK_DIM);
    text(p, c + vec2(r + 12.0, 7.0), Align2::LEFT_CENTER, &param.to_string(), regular(12.5), INK, 0.0);
}

/// The big key that runs the scan without a keyboard.
fn scan_key(ui: &Ui, rect: Rect, gate: bool, scanning: bool, one_shot: bool, shared: &Shared) {
    let resp = ui.interact(rect, egui::Id::new("kspace-scan-key"), Sense::click());
    if resp.clicked() {
        shared.gui_gate.store(!gate, Ordering::Relaxed);
    }
    let (hovered, down) = (resp.hovered(), resp.is_pointer_button_down_on());
    resp.on_hover_text(if one_shot {
        "Play one shot (A2) without a keyboard"
    } else {
        "Run the scan (A2) without a keyboard"
    });
    let p = ui.painter();
    let color = if gate { AMBER } else { GREEN };
    if !down {
        shadow(p, rect, 17.0, 6, 2, 60);
    }
    let lift = if hovered { 0.08 } else { 0.0 };
    plate(
        p,
        rect,
        17.0,
        mix(mix(color, Color32::WHITE, 0.28 + lift), INK, if down { 0.1 } else { 0.0 }),
        mix(color, INK, 0.12 - lift),
        mix(color, INK, 0.35),
    );
    p.line_segment(
        [rect.left_top() + vec2(17.0, 1.5), rect.right_top() + vec2(-17.0, 1.5)],
        Stroke::new(1.0_f32, Color32::from_white_alpha(120)),
    );
    // Lamp: lit whenever something is scanning.
    let lamp = pos2(rect.left() + 20.0, rect.center().y);
    if scanning {
        halo(p, lamp, 2.0, 9.0, Color32::from_white_alpha(150));
    }
    p.circle_filled(lamp, 3.2, if scanning { Color32::WHITE } else { Color32::from_white_alpha(90) });
    let label = if gate { "STOP" } else if one_shot { "TRIGGER" } else { "SCAN" };
    text(p, rect.center() + vec2(9.0, -0.5), Align2::CENTER_CENTER, label, semibold(15.0), Color32::WHITE, 1.6);
}

// --- The machine ----------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn scanner_card(
    ui: &mut Ui,
    setter: &ParamSetter,
    params: &KSpaceParams,
    shared: &Shared,
    state: &mut State,
    rect: Rect,
    picture_h: f32,
    seq: Seq,
) {
    let p = ui.painter().clone();
    card(&p, rect);
    let bore = params.bore.value().to_index().min(4);
    let scanner = &SCANNERS[bore];
    let pic = Rect::from_min_size(rect.min + vec2(1.0, 1.0), vec2(rect.width() - 2.0, picture_h));
    if let Some(tex) = state.scanners.get(bore) {
        egui::Image::new(tex)
            .corner_radius(CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 })
            .paint_at(ui, pic);
    }
    let at = |q: [f32; 2]| pic.min + vec2(q[0] * pic.width(), q[1] * pic.height());
    let iso = at(scanner.iso);
    let axes = scanner.axes.map(|a| (at(a) - iso) / 0.4);
    let scanning = shared.voices.load(Ordering::Relaxed) > 0;
    let time = ui.input(|i| i.time) as f32;

    // The planning overlay only shows while it is of use: for a moment after the slice, the
    // coils or the cold head change, and while the pointer is over the picture. Then it fades.
    let now = ui.input(|i| i.time);
    let coils = [params.x_on.value(), params.y_on.value(), params.z_on.value()];
    let seen = [
        params.plane.value().to_index() as i32,
        (params.tilt.value() * 4.0).round() as i32,
        (params.rotate.value() * 4.0).round() as i32,
        coils[0] as i32,
        coils[1] as i32,
        coils[2] as i32,
        (seq == Seq::ColdHead) as i32,
    ];
    if state.slice_seen.is_some_and(|old| old != seen) {
        state.overlay_until = state.overlay_until.max(now + 2.4);
    }
    state.slice_seen = Some(seen);
    if ui.rect_contains_pointer(pic) {
        state.overlay_until = state.overlay_until.max(now + 0.9);
    }
    let o = ((state.overlay_until - now) / 0.8).clamp(0.0, 1.0) as f32;

    if o > 0.004 {
        // A white veil pushes the photograph back, so the drawing stands in front of it.
        p.rect_filled(pic, CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, alpha(Color32::WHITE, 0.34 * o));
        let white = alpha(Color32::WHITE, o);
        if seq == Seq::ColdHead {
            // The cold head is the thing on top.
            let c = at(scanner.coldhead);
            let pulse = if scanning { 0.5 + 0.5 * (time * std::f32::consts::TAU * 1.2).sin() } else { 0.3 };
            halo(&p, c, 4.0, 26.0 + 8.0 * pulse, alpha(ICE, (0.45 + 0.3 * pulse) * o));
            p.circle_stroke(c, 15.0, Stroke::new(4.0_f32, white));
            p.circle_stroke(c, 15.0, Stroke::new(1.8_f32, alpha(ICE, o)));
            let tag = Rect::from_min_size(c + vec2(-39.0, 26.0), vec2(78.0, 20.0));
            p.line_segment([c + vec2(0.0, 15.0), tag.center_top()], Stroke::new(1.4_f32, alpha(ICE, o)));
            p.rect_filled(tag, CornerRadius::same(4), white);
            p.rect_stroke(tag, CornerRadius::same(4), Stroke::new(1.0_f32, alpha(ICE, o)), StrokeKind::Inside);
            text(&p, tag.center(), Align2::CENTER_CENTER, "COLD HEAD", condensed(12.0), alpha(mix(ICE, INK, 0.35), o), 0.8);
        } else {
            // The slice, drawn through the isocentre the way it is planned on a console.
            let rot = seq::orientation(params.plane.value().to_index(), params.tilt.value(), params.rotate.value());
            let project = |v: [f32; 3], len: f32| (axes[0] * v[0] + axes[1] * v[1] + axes[2] * v[2]) * len;
            let (r, ph, s) = (project(rot[0], 0.46), project(rot[1], 0.46), project(rot[2], 0.6));
            let quad = [iso - r - ph, iso + r - ph, iso + r + ph, iso - r + ph];
            // Seen edge-on, the slice is a line: its two sides fall onto each other, and a
            // polygon with corners that sharp would be drawn with spikes right across the picture.
            let edge_on = (r.x * ph.y - r.y * ph.x).abs() < 0.07 * r.length() * ph.length() + 1.0;
            let edges: Vec<[Pos2; 2]> = if edge_on {
                let along = if r.length() > ph.length() { r.normalized() } else { ph.normalized() };
                let reach = quad.map(|q| (q - iso).dot(along));
                let (lo, hi) = (reach.iter().copied().fold(f32::MAX, f32::min), reach.iter().copied().fold(f32::MIN, f32::max));
                vec![[iso + along * lo, iso + along * hi]]
            } else {
                p.add(Shape::convex_polygon(quad.to_vec(), alpha(TEAL, 0.42 * o), Stroke::NONE));
                (0..4).map(|k| [quad[k], quad[(k + 1) % 4]]).collect()
            };
            // The outline edge by edge, with a dot on every corner: a stroked path would mitre
            // the sharp corners of a slice that is nearly edge-on into long points.
            for (width, color) in [(5.0_f32, white), (2.0, alpha(TEAL_DARK, o))] {
                for e in &edges {
                    p.line_segment(*e, Stroke::new(width, color));
                    p.circle_filled(e[0], 0.5 * width, color);
                    p.circle_filled(e[1], 0.5 * width, color);
                }
            }
            // Readout direction, and the slice normal with its arrow head.
            p.line_segment([iso, iso + r], Stroke::new(1.4_f32, white));
            p.line_segment([iso, iso + s], Stroke::new(5.0_f32, white));
            p.line_segment([iso, iso + s], Stroke::new(2.2_f32, alpha(TEAL_DARK, o)));
            p.circle_filled(iso + s, 5.0, white);
            p.circle_filled(iso + s, 3.2, alpha(TEAL_DARK, o));
            p.circle_filled(iso, 3.6, alpha(TEAL_DARK, o));
            p.circle_filled(iso, 2.0, white);

            // The coil axes on their own little plate, lit when their coil is on.
            let origin = pic.left_bottom() + vec2(40.0, -34.0);
            let pad = Rect::from_min_max(origin + vec2(-30.0, -54.0), origin + vec2(52.0, 24.0));
            p.rect_filled(pad, CornerRadius::same(6), alpha(Color32::WHITE, 0.86 * o));
            p.rect_stroke(pad, CornerRadius::same(6), Stroke::new(1.0_f32, alpha(rgb(168, 177, 187), o)), StrokeKind::Inside);
            for k in 0..3 {
                let d = axes[k] * 0.36;
                let color = alpha(if coils[k] { COIL_INK[k] } else { OFF }, o);
                p.line_segment([origin, origin + d], Stroke::new(2.2_f32, color));
                text(&p, origin + d * 1.4, Align2::CENTER_CENTER, ["X", "Y", "Z"][k], semibold(11.5), color, 0.0);
            }
        }
    }

    // The type plate: a raised label, like the rest of the panel.
    let bore_name = BORE_NAMES[bore].0.to_uppercase();
    // Wide enough for the longest of its two lines, with the same margin on both sides.
    let plate_w = (caption_width(&p, &bore_name) + 22.0).max(120.0).round();
    let plate_rect = Rect::from_min_max(pic.right_bottom() + vec2(-10.0 - plate_w, -62.0), pic.right_bottom() + vec2(-10.0, -10.0));
    shadow(&p, plate_rect, 6.0, 10, 3, 90);
    plate(&p, plate_rect, 6.0, Color32::WHITE, rgb(236, 239, 243), rgb(160, 169, 179));
    p.line_segment([plate_rect.left_top() + vec2(6.0, 1.5), plate_rect.right_top() + vec2(-6.0, 1.5)], Stroke::new(1.0_f32, Color32::WHITE));
    text(&p, plate_rect.right_center() + vec2(-10.0, -8.0), Align2::RIGHT_CENTER, &format!("{:.1} T", params.field.value()), semibold(25.5), INK, 0.5);
    caption(&p, plate_rect.right_center() + vec2(-11.0, 13.0), Align2::RIGHT_CENTER, &bore_name, INK_SOFT);
    if scanning {
        // One orange for the lamp and its label, light enough not to sink into the grey of the
        // void. The lamp sits a pixel below the line of the caption, on the middle of its capitals.
        let lamp = rgb(255, 166, 72);
        let c = pic.right_top() + vec2(-20.0, 23.0);
        halo(&p, c, 2.0, 9.0, alpha(lamp, 0.6));
        p.circle_filled(c, 3.5, lamp);
        caption(&p, c - vec2(11.0, 1.0), Align2::RIGHT_CENTER, "SCANNING", lamp);
    }

    // Magnet selection.
    p.line_segment([pic.left_bottom(), pic.right_bottom()], Stroke::new(1.0_f32, CARD_EDGE));
    let foot = Rect::from_min_max(pos2(rect.left(), pic.bottom()), rect.max);
    let cy = foot.center().y;
    let step = |delta: i32| {
        let next = (bore as i32 + delta).rem_euclid(5);
        set_norm(setter, &params.bore, next as f32 / 4.0);
    };
    if arrow_key(ui, Rect::from_min_size(pos2(foot.left() + 10.0, cy - 12.0), vec2(28.0, 24.0)), "bore-prev", false, "Previous magnet") {
        step(-1);
    }
    if arrow_key(ui, Rect::from_min_size(pos2(foot.right() - 38.0, cy - 12.0), vec2(28.0, 24.0)), "bore-next", true, "Next magnet") {
        step(1);
    }
    for i in 0..5 {
        let c = pos2(foot.center().x - 96.0 + i as f32 * 48.0, cy);
        let hit = Rect::from_center_size(c, vec2(46.0, 26.0));
        let resp = ui.interact(hit, egui::Id::new(("kspace-bore", i)), Sense::click());
        if resp.clicked() {
            set_norm(setter, &params.bore, i as f32 / 4.0);
        }
        let hovered = resp.hovered();
        resp.on_hover_text(format!("{}\n{}", BORE_NAMES[i].0, BORE_NAMES[i].1));
        let label = ["CLOSED", "WIDE", "SHORT", "HEAD", "OPEN"][i];
        let ink = if i == bore { TEAL_DARK } else if hovered { INK_SOFT } else { INK_DIM };
        text(&p, c - vec2(0.0, 3.0), Align2::CENTER_CENTER, label, condensed(11.5), ink, 0.6);
        p.circle_filled(c + vec2(0.0, 8.0), 2.2, if i == bore { TEAL } else { rgb(196, 203, 211) });
    }
}

fn hardware_card(ui: &mut Ui, setter: &ParamSetter, params: &KSpaceParams, rect: Rect, seq: Seq) {
    let p = ui.painter().clone();
    card(&p, rect);
    card_title(&p, rect, "MAGNET & GRADIENTS");
    let on = seq != Seq::ColdHead;
    let dx = (rect.width() - 28.0) / 3.0;
    let x = |i: usize| rect.left() + 14.0 + dx * (i as f32 + 0.5);
    let room = rect.height() - 34.0;
    let (y1, y2) = (rect.top() + 34.0 + 0.27 * room + 4.0, rect.top() + 34.0 + 0.75 * room + 2.0);
    let k = |name, tip| Knob::new(name, tip).radius(23.0).enabled(on);
    k("FIELD B0", "Low field: quiet, with long ringing resonances. High field: loud, hard and dry, the structure braked by its own eddy currents. Also affects timing in certain sequences")
        .show(ui, setter, &params.field, pos2(x(0), y1));
    k("GRADIENT", "Gradient amplitude: slower ramps, more saturation").show(ui, setter, &params.gradient, pos2(x(1), y1));
    k("SLEW RATE", "How fast the gradients ramp, determining the brightness of the scanner").show(ui, setter, &params.slew, pos2(x(2), y1));
    k("BODY SIZE", "Scales every resonance of the structure").show(ui, setter, &params.size, pos2(x(0), y2));
    k("DAMPING", "From a bare cryostat that rings long and loud to a heavily damped, quiet bore").bipolar().show(ui, setter, &params.damping, pos2(x(1), y2));
    k("RATTLE", "How loose the covers, trays and small parts are, creating more or less rattle as they vibrate with the coils").show(ui, setter, &params.rattle, pos2(x(2), y2));
}

// --- The monitor ----------------------------------------------------------------------------

fn monitor_panel(
    ui: &mut Ui,
    setter: &ParamSetter,
    params: &KSpaceParams,
    shared: &Shared,
    state: &mut State,
    rect: Rect,
    seq: Seq,
) {
    let p = ui.painter().clone();
    let info = seq.info();
    // Bezel and glass.
    shadow(&p, rect, 10.0, 14, 3, 60);
    plate(&p, rect, 10.0, rgb(58, 66, 75), rgb(30, 36, 43), rgb(22, 27, 33));
    let screen = rect.shrink(7.0);
    p.rect_filled(screen, CornerRadius::same(5), SCREEN);
    p.rect_stroke(screen, CornerRadius::same(5), Stroke::new(1.0_f32, rgb(4, 9, 13)), StrokeKind::Inside);

    // Status line.
    let y = screen.top() + 15.0;
    let is_cold = seq == Seq::ColdHead;
    let accent = if is_cold { rgb(120, 190, 255) } else { rgb(64, 214, 222) };
    text(&p, pos2(screen.left() + 12.0, y), Align2::LEFT_CENTER, &info.name.to_uppercase(), semibold(13.0), accent, 1.2);
    let tf = shared.tf_us.load(Ordering::Relaxed) as f32 * 1e-6;
    let ts = shared.ts_ms.load(Ordering::Relaxed) as f32;
    let voices = shared.voices.load(Ordering::Relaxed);
    let mut x = screen.right() - 12.0;
    let mut readout = |label: &str, value: String| {
        let r = text(&p, pos2(x, y), Align2::RIGHT_CENTER, &value, mono(12.0), SCREEN_TEXT, 0.0);
        let r2 = text(&p, pos2(r.left() - 5.0, y), Align2::RIGHT_CENTER, label, condensed(11.0), SCREEN_DIM, 0.6);
        x = r2.left() - 14.0;
    };
    if voices > 0 && !is_cold {
        readout("TRAIN", format!("{}", shared.train_n.load(Ordering::Relaxed)));
    }
    if ts > 0.0 {
        readout(if is_cold { "CYCLE" } else { "SHOT" }, if ts >= 1000.0 { format!("{:.2} s", ts / 1000.0) } else { format!("{ts:.0} ms") });
    }
    if tf > 0.0 {
        readout("PERIOD", format!("{:.2} ms  {:.0} Hz", tf * 1e3, 1.0 / tf));
    }

    // Traces.
    let scope = Rect::from_min_max(pos2(screen.left() + 8.0, screen.top() + 30.0), pos2(screen.right() - 66.0, screen.bottom() - 34.0));
    draw_scope(&p, scope, shared, SPANS[state.span].0, is_cold);

    // Soft keys down the side of the display select its time span.
    {
        let x = screen.right() - 60.0;
        let kh = (scope.height() - 16.0 - 3.0 * 5.0) / 4.0;
        text(&p, pos2(x + 25.0, scope.top() + 6.0), Align2::CENTER_CENTER, "SPAN", condensed(10.5), SCREEN_DIM, 0.8);
        for (i, (_, name)) in SPANS.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, scope.top() + 16.0 + i as f32 * (kh + 5.0)), vec2(50.0, kh));
            let resp = ui.interact(r, egui::Id::new(("kspace-span", i)), Sense::click());
            if resp.clicked() {
                state.span = i;
            }
            let on = state.span == i;
            let c = if on { accent } else if resp.hovered() { SCREEN_TEXT } else { SCREEN_DIM };
            p.rect_filled(r, CornerRadius::same(4), if on { mix(SCREEN, accent, 0.22) } else { rgb(15, 27, 36) });
            p.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0_f32, alpha(c, if on { 0.95 } else { 0.35 })), StrokeKind::Inside);
            if on {
                p.rect_filled(Rect::from_min_size(r.left_top() + vec2(0.0, 5.0), vec2(2.5, kh - 10.0)), CornerRadius::same(1), accent);
            }
            text(&p, r.center(), Align2::CENTER_CENTER, name, mono(11.0), c, 0.0);
        }
    }

    // Scan position.
    let yb = screen.bottom() - 17.0;
    let detail = match seq {
        Seq::Dwi => "DIFFUSION DIRECTION",
        Seq::Localizer => "PLANE",
        Seq::Propeller => "BLADE ANGLE",
        Seq::Spiral => "INTERLEAF",
        Seq::ColdHead => "NOT USED",
        _ => "PHASE ENCODING",
    };
    text(&p, pos2(screen.left() + 12.0, yb - 5.0), Align2::LEFT_CENTER, "SCAN POSITION", condensed(11.0), SCREEN_TEXT, 0.6);
    text(&p, pos2(screen.left() + 12.0, yb + 6.0), Align2::LEFT_CENTER, detail, condensed(10.0), SCREEN_DIM, 0.6);
    let bar = Rect::from_min_max(pos2(screen.left() + 126.0, yb - 9.0), pos2(screen.right() - 14.0, yb + 9.0));
    scan_slider(ui, setter, &params.position, bar, shared, !is_cold, accent);
}

/// The scan position. While the scan runs the handle follows it; grabbing the handle holds
/// the scan where the handle is, and letting go lets it carry on from there.
fn scan_slider(ui: &Ui, setter: &ParamSetter, param: &FloatParam, rect: Rect, shared: &Shared, enabled: bool, color: Color32) {
    let id = egui::Id::new("kspace-scan-position");
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let down = resp.is_pointer_button_down_on();
    let was_down: bool = ui.memory(|m| m.data.get_temp(id)).unwrap_or(false);
    let live = shared.progress.load(Ordering::Relaxed);
    let mut shown = if live != u32::MAX && enabled { live as f32 / 65535.0 } else { param.unmodulated_normalized_value() };
    if down && !was_down {
        setter.begin_set_parameter(param);
    }
    if down {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            shown = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            setter.set_parameter_normalized(param, shown);
        }
    }
    if !down && was_down {
        setter.end_set_parameter(param);
    }
    ui.memory_mut(|m| m.data.insert_temp(id, down));
    shared.scrub.store(down, Ordering::Relaxed);
    resp.on_hover_text("Where in the scan a note starts. It follows the scan while it runs; hold it to hold the scan");

    let p = ui.painter();
    let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), 7.0));
    p.rect_filled(bar, CornerRadius::same(3), rgb(20, 34, 44));
    for i in 1..16 {
        let x = bar.left() + bar.width() * i as f32 / 16.0;
        p.line_segment([pos2(x, bar.top() + 1.0), pos2(x, bar.bottom() - 1.0)], Stroke::new(1.0_f32, SCREEN));
    }
    let c = if enabled { color } else { SCREEN_DIM };
    let x = bar.left() + bar.width() * shown;
    p.rect_filled(Rect::from_min_max(bar.min, pos2(x, bar.bottom())), CornerRadius::same(3), alpha(c, 0.55));
    let handle = Rect::from_center_size(pos2(x, bar.center().y), vec2(if down { 8.0 } else { 6.0 }, 16.0));
    p.rect_filled(handle.expand(3.0), CornerRadius::same(4), alpha(c, 0.22));
    p.rect_filled(handle, CornerRadius::same(2), c);
}

/// The last moments of the three coil currents, like a pulse sequence diagram that is running.
fn draw_scope(p: &Painter, rect: Rect, shared: &Shared, span_s: f32, idle: bool) {
    let p = p.with_clip_rect(rect);
    let rate = shared.scope_rate.load(Ordering::Relaxed) as f32;
    let n = ((span_s * rate) as usize).clamp(16, SCOPE_LEN - 64);
    let end = shared.scope_pos.load(Ordering::Relaxed);
    let lane = rect.height() / 3.0;
    let x0 = rect.left() + 30.0;
    let width = rect.right() - x0 - 4.0;
    let cols = width as usize;
    // Graticule.
    for i in 0..=10 {
        let x = x0 + width * i as f32 / 10.0;
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0_f32, SCREEN_GRID));
    }

    for coil in 0..3 {
        let mid = rect.top() + lane * (coil as f32 + 0.5);
        p.line_segment([pos2(x0, mid), pos2(rect.right() - 4.0, mid)], Stroke::new(1.0_f32, SCREEN_GRID));
        let color = if idle { SCREEN_DIM } else { COIL[coil] };
        text(&p, pos2(rect.left() + 6.0, mid), Align2::LEFT_CENTER, ["Gx", "Gy", "Gz"][coil], semibold(12.5), color, 0.0);
        let scale = 0.42 * lane;
        let data = &shared.scope[coil];
        let y = |v: f32| mid - scale * v.clamp(-1.15, 1.15);
        if n <= cols {
            let get = |k: usize| f32::from_bits(data[(end + SCOPE_LEN - n + k) % SCOPE_LEN].load(Ordering::Relaxed));
            let points: Vec<Pos2> = (0..n).map(|k| pos2(x0 + width * k as f32 / (n - 1) as f32, y(get(k)))).collect();
            // A phosphor glow under the trace.
            p.add(Shape::line(points.clone(), Stroke::new(4.0_f32, alpha(color, 0.16))));
            p.add(Shape::line(points, Stroke::new(1.3_f32, color)));
        } else {
            // More samples than pixels: every column shows the range of a fixed group of
            // samples. The groups are tied to the running sample count, not to the moving
            // edge of the window, so a column keeps its shape as it travels across.
            let per = n.div_ceil(cols);
            let last = end - end % per;
            let (mut prev_lo, mut prev_hi) = (0.0f32, 0.0f32);
            for c in 0..cols {
                let start = last.wrapping_sub((cols - c) * per);
                let (mut lo, mut hi) = (f32::MAX, f32::MIN);
                for k in 0..per {
                    let v = f32::from_bits(data[start.wrapping_add(k) % SCOPE_LEN].load(Ordering::Relaxed));
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
                // Join up with the neighbouring column.
                let (a, b) = if c == 0 { (lo, hi) } else { (lo.min(prev_hi), hi.max(prev_lo)) };
                (prev_lo, prev_hi) = (lo, hi);
                let x = x0 + c as f32 + 0.5;
                let (top, bottom) = (y(b) - 0.65, y(a) + 0.65);
                p.line_segment([pos2(x, top - 1.5), pos2(x, bottom + 1.5)], Stroke::new(1.0_f32, alpha(color, 0.16)));
                p.line_segment([pos2(x, top), pos2(x, bottom)], Stroke::new(1.0_f32, color));
            }
        }
    }
}

// --- Tabs -----------------------------------------------------------------------------------

fn tab_panel(ui: &mut Ui, setter: &ParamSetter, params: &KSpaceParams, state: &mut State, rect: Rect, seq: Seq) {
    let p = ui.painter().clone();
    let body = Rect::from_min_max(rect.min + vec2(0.0, 30.0), rect.max);
    card(&p, body);
    let tabs = [(Tab::Protocol, "PROTOCOL"), (Tab::Mixer, "LAYERS & COILS"), (Tab::Room, "ROOM & AMP")];
    let mut x = rect.left() + 10.0;
    for (tab, name) in tabs {
        let w = 34.0 + 7.4 * name.len() as f32;
        let r = Rect::from_min_size(pos2(x, rect.top()), vec2(w, 31.0));
        let resp = ui.interact(r, egui::Id::new(("kspace-tab", name)), Sense::click());
        if resp.clicked() {
            state.tab = tab;
        }
        let on = state.tab == tab;
        if on {
            // The selected tab is part of the card.
            let shape = Rect::from_min_max(r.min, r.max + vec2(0.0, 8.0));
            let clip = p.with_clip_rect(Rect::from_min_max(r.min - vec2(2.0, 2.0), pos2(r.right() + 2.0, body.top() + 1.5)));
            plate(&clip, shape, 7.0, rgb(252, 253, 254), rgb(250, 251, 252), CARD_EDGE);
            clip.rect_filled(Rect::from_min_size(r.min + vec2(12.0, 0.0), vec2(w - 24.0, 2.5)), CornerRadius::same(1), TEAL);
        }
        let ink = if on { INK } else if resp.hovered() { INK_SOFT } else { INK_DIM };
        text(&p, r.center() + vec2(0.0, 1.0), Align2::CENTER_CENTER, name, semibold(12.5), ink, 1.2);
        x += w + 2.0;
    }
    let inner = body.shrink2(vec2(16.0, 14.0));
    match state.tab {
        Tab::Protocol => protocol_tab(ui, setter, params, inner, seq),
        Tab::Mixer => mixer_tab(ui, setter, params, inner, seq),
        Tab::Room => room_tab(ui, setter, params, inner),
    }
}

fn protocol_tab(ui: &mut Ui, setter: &ParamSetter, params: &KSpaceParams, r: Rect, seq: Seq) {
    let is_cold = seq == Seq::ColdHead;
    // Row 1: where pitch and rhythm come from.
    let row = Rect::from_min_size(r.min + vec2(0.0, 2.0), vec2(r.width(), 28.0));
    caption(ui.painter(), row.left_center() + vec2(0.0, 0.0), Align2::LEFT_CENTER, "PITCH", INK_DIM);
    selector(
        ui,
        setter,
        &params.pitch_mode,
        Rect::from_min_size(row.min + vec2(36.0, 0.0), vec2(176.0, 28.0)),
        &["PROTOCOL", "KEYBOARD"],
        &[
            "The fast period comes from the protocol. Notes only start and stop the scan",
            "The fast period follows the played note. The scanner body stays the same and the sequence is retuned",
        ],
    );
    let kw = (row.right() - (row.left() + 224.0) - 12.0) / 3.0;
    toggle(ui, setter, &params.sync, Rect::from_min_size(row.min + vec2(224.0, 2.0), vec2(kw, 24.0)), "TEMPO SYNC", TEAL, "Lock the shot period to the host tempo");
    toggle(
        ui,
        setter,
        &params.one_shot,
        Rect::from_min_size(row.min + vec2(230.0 + kw, 2.0), vec2(kw, 24.0)),
        "ONE SHOT",
        AMBER,
        "Every note plays only one shot of the sequence, rather than running a scan for as long as it is held",
    );
    // One key with three states: off, resume, locked to the song.
    let (label, lit, color, tip, next) = match params.resume.value() {
        ResumeMode::Off => (
            "RESUME",
            false,
            TEAL,
            "Off: every note starts at the selected scan position. Click to make subsequent notes resume the scan from the release point",
            ResumeMode::Notes,
        ),
        ResumeMode::Notes => (
            "RESUME",
            true,
            TEAL,
            "Every note carries on from where the last one left the scan. Starting playback in the host, or moving the scan position, goes back to the original position. Click to lock the scan to the song time",
            ResumeMode::Song,
        ),
        ResumeMode::Song => (
            "SONG LOCK",
            true,
            AMBER,
            "The scan runs with the song time, at the scan speed, from the position set at the start of the song: the same place in the song is the same place in the scan. Click to switch off",
            ResumeMode::Off,
        ),
    };
    if key(ui, Rect::from_min_size(row.min + vec2(236.0 + 2.0 * kw, 2.0), vec2(kw, 24.0)), "resume", label, lit, color, tip) {
        set(setter, &params.resume, next);
    }

    // The same dials mean something else for the cold head.
    let (shot, train, bw, prep) = if is_cold {
        (
            ("CYCLE", "Length of one cycle of the cooler. 0.83 s is a 60 Hz machine, 1 s a 50 Hz one"),
            ("STROKE", "How long the hiss of each stroke lasts"),
            ("HISS TONE", "How bright the hiss is when the valve opens"),
            ("EXHAUST", "Level of the second, softer stroke of each cycle"),
        )
    } else {
        (
            ("SHOT", "Shot period (slice or shot interval) relative to the protocol"),
            ("TRAIN", "How much of each shot is filled with echoes or lines. The middle is the protocol default"),
            ("BANDWIDTH", "Receiver bandwidth: short, strong readout lobes or long, weak ones"),
            // What the preparation is depends on the sequence, and most have none.
            match seq {
                Seq::Dwi => ("B-VALUE", "Diffusion weighting: how long, and so how heavy, the pair of diffusion lobes is"),
                Seq::Stir => ("INV TIME", "Inversion time: the pause between the inversion and the echo train. It also follows the field strength"),
                Seq::Flair | Seq::Mprage => ("INV SPOILER", "Size of the spoiler that follows every inversion pulse"),
                Seq::Dixon => ("FAT SAT", "Size of the fat saturation spoiler before each shot. At zero there is none"),
                _ => ("PREP", "This sequence has no preparation"),
            },
        )
    };
    let has_prep = is_cold || matches!(seq, Seq::Dwi | Seq::Stir | Seq::Flair | Seq::Mprage | Seq::Dixon);
    let dx = r.width() / 6.0;
    let x = |i: usize| r.left() + dx * (i as f32 + 0.5);
    let yd = r.top() + 0.46 * r.height();
    let y1 = 0.5 * (r.top() + 30.0 + yd) + 8.0;
    Knob::new("OCTAVE", "").show(ui, setter, &params.octave, pos2(x(0), y1));
    Knob::new("TUNE", "").bipolar().show(ui, setter, &params.tune, pos2(x(1), y1));
    if params.sync.value() {
        Knob::new(shot.0, "Shot period as a note value").show(ui, setter, &params.division, pos2(x(2), y1));
    } else {
        Knob::new(shot.0, shot.1).show(ui, setter, &params.tr, pos2(x(2), y1));
    }
    Knob::new(train.0, train.1).bipolar().show(ui, setter, &params.train, pos2(x(3), y1));
    // Shot, train and scan speed are the timing of the scan: they stand together.
    Knob::new("SCAN SPEED", "How fast the scan position advances. At zero, the scan position remains at the slider position")
        .enabled(!is_cold)
        .show(ui, setter, &params.evolve, pos2(x(4), y1));
    Knob::new(bw.0, bw.1).show(ui, setter, &params.bandwidth, pos2(x(5), y1));

    ui.painter().line_segment([pos2(r.left(), yd), pos2(r.right(), yd)], Stroke::new(1.0_f32, rgb(222, 227, 232)));

    // Row 3: the preparation, which for most sequences that have one is an inversion, on the
    // left, the slice on the right.
    let y2 = 0.5 * (yd + r.bottom()) + 10.0;
    caption(ui.painter(), pos2(r.left(), yd + 13.0), Align2::LEFT_CENTER, if is_cold { "SECOND STROKE" } else { "PREPARATION" }, INK_DIM);
    let ir = matches!(seq, Seq::Mprage | Seq::Stir | Seq::Flair);
    Knob::new(prep.0, prep.1).enabled(has_prep).show(ui, setter, &params.prep, pos2(x(0), y2));
    Knob::new(
        "IR PART",
        "Inversion recovery sequences (MP-RAGE, STIR, FLAIR): play everything, only the inversion pulses, or only the readout. With One Shot the two halves can be triggered separately",
    )
    .enabled(ir)
    .show(ui, setter, &params.ir_part, pos2(x(1), y2));
    Knob::new("IR GROUP", "FLAIR: how many inversions, and then how many echo trains, make up one pass")
        .enabled(seq == Seq::Flair)
        .show(ui, setter, &params.ir_group, pos2(x(2), y2));
    let xs = r.left() + dx * 3.0 + 6.0;
    ui.painter().line_segment([pos2(xs, yd + 8.0), pos2(xs, r.bottom())], Stroke::new(1.0_f32, rgb(222, 227, 232)));
    Knob::new("TILT", "Oblique slice: tilts the slice towards the phase axis, spreading the lobes over two coils")
        .bipolar()
        .enabled(!is_cold)
        .show(ui, setter, &params.tilt, pos2(xs + 14.0 + 0.28 * (r.right() - xs - 14.0), y2 - 18.0));
    Knob::new("ROTATE", "In-plane rotation. At 90 degrees readout and phase encoding have swapped coils")
        .bipolar()
        .enabled(!is_cold)
        .show(ui, setter, &params.rotate, pos2(xs + 14.0 + 0.72 * (r.right() - xs - 14.0), y2 - 18.0));
    caption(ui.painter(), pos2(xs + 14.0, yd + 13.0), Align2::LEFT_CENTER, "SLICE", INK_DIM);
    let plane = Rect::from_min_max(pos2(xs + 14.0, r.bottom() - 28.0), pos2(r.right(), r.bottom()));
    selector(
        ui,
        setter,
        &params.plane,
        plane,
        &["AXIAL", "SAGITTAL", "CORONAL"],
        &[
            "Slice select on Z, readout on X, phase encoding on Y",
            "Slice select on X, readout on Z, phase encoding on Y",
            "Slice select on Y, readout on X, phase encoding on Z",
        ],
    );
}

fn mixer_tab(ui: &mut Ui, setter: &ParamSetter, params: &KSpaceParams, r: Rect, seq: Seq) {
    let info = seq.info();
    let is_cold = seq == Seq::ColdHead;
    let layers: [(&BoolParam, &FloatParam, &str); 5] = [
        (&params.slice_on, &params.slice, "Slice"),
        (&params.phase_on, &params.phase, "Phase"),
        (&params.read_on, &params.read, "Readout"),
        (&params.spoil_on, &params.spoil, "Spoilers"),
        (&params.prep_on, &params.prep_lvl, "Prep"),
    ];
    let coils: [(&BoolParam, &FloatParam, &str); 3] =
        [(&params.x_on, &params.x, "X coil"), (&params.y_on, &params.y, "Y coil"), (&params.z_on, &params.z, "Z coil")];
    let gap = 22.0;
    let w = (r.width() - gap) / 8.0;
    let p = ui.painter().clone();
    caption(&p, r.left_top() + vec2(2.0, 5.0), Align2::LEFT_CENTER, if is_cold { "COMPONENTS" } else { "SEQUENCE LAYERS" }, INK_DIM);
    caption(&p, pos2(r.left() + 5.0 * w + gap + 2.0, r.top() + 5.0), Align2::LEFT_CENTER, "GRADIENT COILS", INK_DIM);
    let xs = r.left() + 5.0 * w + 0.5 * gap;
    p.line_segment([pos2(xs, r.top()), pos2(xs, r.bottom())], Stroke::new(1.0_f32, rgb(222, 227, 232)));

    let strip = |i: usize, x: f32, on: &BoolParam, lvl: &FloatParam, name: &str, color: Color32, used: bool| {
        let cx = x + 0.5 * w;
        let lit = if used { color } else { OFF };
        // The name is the channel's on/off key.
        let k = Rect::from_min_size(pos2(x + 3.0, r.top() + 22.0), vec2(w - 6.0, 46.0));
        let tip = if used { "Click to switch this layer on or off" } else { "Not used by this sequence" };
        if label_key(ui, k, ("strip", i), &name.to_uppercase(), on.value(), lit, tip, used) {
            set(setter, on, !on.value());
        }
        let slot = Rect::from_min_max(pos2(cx - 18.0, k.bottom() + 12.0), pos2(cx + 18.0, r.bottom() - 26.0));
        fader(ui, setter, lvl, slot, lit, on.value(), used);
        let ink = if !used { OFF } else if on.value() { INK } else { INK_DIM };
        text(&p, pos2(cx, r.bottom() - 9.0), Align2::CENTER_CENTER, &lvl.to_string(), regular(12.5), ink, 0.0);
    };
    for (i, (on, lvl, fallback)) in layers.into_iter().enumerate() {
        let used = !info.layers[i].is_empty();
        let name = if used { info.layers[i] } else { fallback };
        strip(i, r.left() + i as f32 * w, on, lvl, name, if is_cold { ICE } else { TEAL }, used);
    }
    for (i, (on, lvl, name)) in coils.into_iter().enumerate() {
        strip(5 + i, r.left() + 5.0 * w + gap + i as f32 * w, on, lvl, name, COIL_INK[i], !is_cold);
    }
}

fn room_tab(ui: &mut Ui, setter: &ParamSetter, params: &KSpaceParams, r: Rect) {
    let p = ui.painter().clone();
    // A floor plan of the suite, with the listener in it.
    let plan = Rect::from_min_size(r.min + vec2(0.0, 22.0), vec2(214.0, r.height() - 52.0));
    caption(&p, r.left_top() + vec2(2.0, 5.0), Align2::LEFT_CENTER, "LISTENING POSITION", INK_DIM);
    recess(&p, plan, 6.0);
    let wall = Stroke::new(3.0_f32, rgb(120, 131, 143));
    let room = Rect::from_min_max(plan.min + vec2(10.0, 10.0), pos2(plan.left() + 148.0, plan.bottom() - 10.0));
    p.rect_filled(room, CornerRadius::same(2), rgb(232, 236, 240));
    p.rect_stroke(room, CornerRadius::same(2), wall, StrokeKind::Inside);
    let ctrl = Rect::from_min_max(pos2(room.right() - 3.0, plan.top() + 10.0), plan.max - vec2(10.0, 10.0));
    p.rect_filled(ctrl, CornerRadius::same(2), rgb(224, 229, 234));
    p.rect_stroke(ctrl, CornerRadius::same(2), wall, StrokeKind::Inside);
    // The window between them.
    let wx = room.right() - 1.5;
    p.line_segment([pos2(wx, room.center().y - 28.0), pos2(wx, room.center().y + 28.0)], Stroke::new(3.0_f32, rgb(150, 205, 230)));
    // Magnet and table, seen from above.
    let magnet = Rect::from_center_size(pos2(room.left() + 50.0, room.center().y - 22.0), vec2(58.0, 52.0));
    shadow(&p, magnet, 8.0, 6, 2, 50);
    plate(&p, magnet, 9.0, Color32::WHITE, rgb(228, 232, 237), rgb(168, 177, 187));
    let bore = Rect::from_center_size(magnet.center(), vec2(20.0, 52.0));
    p.rect_filled(bore, CornerRadius::same(0), rgb(205, 212, 219));
    let table = Rect::from_min_size(pos2(magnet.center().x - 8.0, magnet.center().y - 6.0), vec2(16.0, 84.0));
    plate(&p, table, 3.0, rgb(92, 104, 117), rgb(70, 81, 93), rgb(60, 70, 81));
    caption(&p, pos2(room.center().x, room.bottom() - 16.0), Align2::CENTER_CENTER, "MAGNET ROOM", INK_DIM);
    caption(&p, pos2(ctrl.center().x, ctrl.bottom() - 16.0), Align2::CENTER_CENTER, "CONTROL", INK_DIM);
    // The desk.
    p.rect_filled(Rect::from_center_size(pos2(ctrl.center().x + 4.0, ctrl.center().y), vec2(12.0, 44.0)), CornerRadius::same(2), rgb(190, 198, 207));

    // The listener walks from inside the bore, into the room, and out to the control room.
    let pos = params.listen.value();
    let path = [
        magnet.center() + vec2(0.0, 2.0),
        pos2(room.left() + 104.0, room.center().y + 34.0),
        pos2(ctrl.center().x - 8.0, ctrl.center().y),
    ];
    let at = if pos < 0.5 {
        path[0] + (path[1] - path[0]) * (pos / 0.5)
    } else {
        path[1] + (path[2] - path[1]) * ((pos - 0.5) / 0.5)
    };
    p.add(Shape::dashed_line(&path, Stroke::new(1.0_f32, alpha(TEAL, 0.5)), 3.0, 3.0));
    let t = ui.input(|i| i.time) as f32;
    halo(&p, at, 3.0, 11.0 + 2.0 * (t * 3.0).sin(), alpha(TEAL, 0.45));
    p.circle_filled(at, 4.5, TEAL);
    p.circle_stroke(at, 4.5, Stroke::new(1.5_f32, Color32::WHITE));
    let place = if pos < 0.25 { "Inside the bore" } else if pos < 0.6 { "In the magnet room" } else { "Behind the control room window" };
    text(&p, pos2(plan.center().x, plan.bottom() + 14.0), Align2::CENTER_CENTER, place, regular(13.0), INK, 0.0);

    let x0 = plan.right() + 10.0;
    let dx = (r.right() - x0) / 3.0;
    let x = |i: usize| x0 + dx * (i as f32 + 0.5);
    let y1 = r.top() + 0.27 * r.height() + 6.0;
    Knob::new("POSITION", "0 %: inside the bore. 50 %: in the magnet room. 100 %: behind the control room window")
        .radius(22.0)
        .show(ui, setter, &params.listen, pos2(x(0), y1));
    Knob::new("ROOM", "How much of the shielded room you hear").radius(22.0).show(ui, setter, &params.room, pos2(x(1), y1));
    Knob::new("WIDTH", "How different the two ears hear the structure").radius(22.0).show(ui, setter, &params.width, pos2(x(2), y1));

    let yd = r.top() + 0.52 * r.height();
    p.line_segment([pos2(x0 + 6.0, yd), pos2(r.right(), yd)], Stroke::new(1.0_f32, rgb(222, 227, 232)));
    caption(&p, pos2(x0 + 8.0, yd + 14.0), Align2::LEFT_CENTER, "GRADIENT AMPLIFIER", INK_DIM);
    let y2 = yd + 0.26 * r.height() + 6.0;
    Knob::new("ATTACK", "How fast the gradients fade in when a note starts").show(ui, setter, &params.attack, pos2(x(0), y2));
    Knob::new("RELEASE", "How long the scan goes on, fading, after a note ends. The structure rings on by itself").show(ui, setter, &params.release, pos2(x(1), y2));
    Knob::new("VELOCITY", "How much the note velocity sets the gradient amplitude. At zero every note is at full strength")
        .show(ui, setter, &params.vel_sens, pos2(x(2), y2));
}

// --- The sequence selector ------------------------------------------------------------------

const FAMILIES: [(&str, &[Seq]); 5] = [
    ("SETUP", &[Seq::Prescan, Seq::Localizer]),
    ("GRADIENT ECHO", &[Seq::Gre, Seq::Ssfp, Seq::Mprage, Seq::Dixon]),
    ("SPIN ECHO", &[Seq::Tse, Seq::Stir, Seq::Flair, Seq::Haste, Seq::Tse3d, Seq::Propeller]),
    ("ECHO PLANAR & SPIRAL", &[Seq::Epi, Seq::Dwi, Seq::Spiral]),
    ("CRYOGENICS", &[Seq::ColdHead]),
];

/// What a sequence feels like, as a schematic: the height (0..1) of the line at pixel `x` of
/// a key that is `n` pixels wide, or nothing. Everything is laid out in whole pixels, so every
/// repetition comes out identical.
fn feel(s: Seq, x: usize, n: usize) -> Option<f32> {
    // Splits the key into `reps` equal periods: the pixel within the period, the period, and
    // which repetition this is. Left-over pixels at the end stay empty.
    let rep = |reps: usize| {
        let period = n / reps;
        (x < period * reps).then_some((x % period, period, x / period))
    };
    // A comb from `start` up to `end` with a line every `spacing` pixels.
    let comb = |xi: usize, start: usize, end: usize, spacing: usize| xi >= start && xi < end && (xi - start) % spacing == 0;
    match s {
        // Three sharp knocks, a long silence, three more.
        Seq::Prescan => rep(2).and_then(|(xi, _, _)| matches!(xi, 0 | 3 | 6).then_some(1.0)),
        // A burst of buzz for each plane.
        Seq::Localizer => rep(3).and_then(|(xi, p, k)| comb(xi, 0, p * 55 / 100, 3).then_some([0.6, 0.85, 0.7][k])),
        // The most even of them all: one steady tone.
        Seq::Gre => (x % 3 == 0).then_some(0.62),
        // The same, higher and tighter.
        Seq::Ssfp => (x % 2 == 0).then_some(0.78),
        // A click, a long even buzz, a breath.
        Seq::Mprage => rep(2).and_then(|(xi, p, _)| {
            if xi == 0 {
                Some(1.0)
            } else {
                comb(xi, 4, p * 82 / 100, 3).then_some(0.62)
            }
        }),
        // A fast tone that throbs.
        Seq::Dixon => {
            let beat = (std::f32::consts::PI * 6.0 * x as f32 / n as f32).sin().abs().powf(0.7);
            (x % 2 == 0).then_some(0.42 + 0.5 * beat)
        }
        // Rapid tapping: one short rasp per slice.
        Seq::Tse => rep(6).and_then(|(xi, p, _)| comb(xi, 0, p * 62 / 100, 3).then_some(0.8)),
        // A tick and a rasp, slower.
        Seq::Stir => rep(3).and_then(|(xi, p, _)| {
            if xi == 0 {
                Some(1.0)
            } else {
                comb(xi, p * 36 / 100, p * 80 / 100, 3).then_some(0.72)
            }
        }),
        // Six ticks, a silence, six rasps, a silence.
        Seq::Flair => {
            // Sizes in pixels: a tick every `t`, then rasps of three lines in slots of `r`.
            let t = (n / 28).max(2);
            let r = (n / 10).max(6);
            let rasps = 6 * t + (n / 12).max(4);
            if x < 6 * t {
                (x % t == 0).then_some(1.0)
            } else if x >= rasps && x < rasps + 6 * r {
                let xi = (x - rasps) % r;
                (xi < 5 && xi % 2 == 0).then_some(0.75)
            } else {
                None
            }
        }
        // Long swells that rise as they go.
        Seq::Haste => rep(2).and_then(|(xi, p, _)| {
            let len = p * 60 / 100;
            comb(xi, 0, len, 2).then_some(0.45 + 0.5 * xi as f32 / len as f32)
        }),
        // A hard attack that rings down.
        Seq::Tse3d => rep(2).and_then(|(xi, p, _)| {
            let len = p * 42 / 100;
            comb(xi, 0, len, 2).then_some(0.95 - 0.5 * (xi as f32 / len as f32).sqrt())
        }),
        // The rasp of a spin echo, turning: louder and softer as the blades come round.
        Seq::Propeller => rep(8).and_then(|(xi, p, k)| {
            let turn = (std::f32::consts::TAU * 1.5 * (k as f32 + 0.5) / 8.0).sin();
            comb(xi, 0, p * 66 / 100, 3).then_some(0.6 + 0.35 * turn)
        }),
        // A stutter of dense little blocks.
        Seq::Epi => rep(9).and_then(|(xi, p, _)| comb(xi, 0, p * 70 / 100, 2).then_some(0.78)),
        // Bang, bang, buzz.
        Seq::Dwi => rep(3).and_then(|(xi, p, _)| {
            let w = (p / 9).max(2);
            if xi < w || (xi >= w + 2 && xi < 2 * w + 2) {
                Some(1.0)
            } else {
                comb(xi, 2 * w + 5, p * 86 / 100, 2).then_some(0.55)
            }
        }),
        Seq::Spiral | Seq::ColdHead => None,
    }
}

/// Draws the schematic of a sequence as a comb of fine lines over a baseline.
fn draw_feel(p: &Painter, rect: Rect, s: Seq, color: Color32) {
    // Whole pixels, so every line is as sharp as the next.
    let left = rect.left().round();
    let base = rect.bottom().round() - 0.5;
    let n = rect.width().floor() as usize;
    p.line_segment([pos2(left, base), pos2(left + n as f32, base)], Stroke::new(1.0_f32, alpha(color, 0.3)));
    let room = rect.height().floor() - 3.0;
    for x in 0..n {
        if let Some(v) = feel(s, x, n) {
            let px = left + x as f32 + 0.5;
            let h = (v * room).round().max(1.0);
            p.line_segment([pos2(px, base - 0.5), pos2(px, base - 0.5 - h)], Stroke::new(1.0_f32, color));
        }
    }
}

/// A spiral readout is a chirp: its frequency falls while the spiral grows outwards.
fn draw_spiral_glyph(p: &Painter, rect: Rect, color: Color32) {
    let mid = rect.center().y;
    p.line_segment([pos2(rect.left(), mid), pos2(rect.right(), mid)], Stroke::new(1.0_f32, alpha(color, 0.3)));
    let n = (rect.width() * 2.0) as usize;
    let mut points = Vec::with_capacity(n);
    for i in 0..n {
        let u = (3.0 * i as f32 / n as f32).fract();
        let x = rect.left() + rect.width() * i as f32 / n as f32;
        // Silent between interleaves.
        let t = (u / 0.78).min(1.0);
        let phase = 16.0 * ((1.0 + 8.0 * t).sqrt() - 1.0);
        let env = if u < 0.78 { (t * 8.0).min(1.0).sqrt() * ((1.0 - t) * 10.0).min(1.0) } else { 0.0 };
        points.push(pos2(x, mid - env * phase.sin() * 0.5 * (rect.height() - 2.0)));
    }
    p.add(Shape::line(points, Stroke::new(1.1_f32, color)));
}

/// The cold head has no coil currents: its two strokes per cycle, as a decaying hiss.
fn draw_cold_glyph(p: &Painter, rect: Rect, color: Color32) {
    let base = rect.bottom() - 1.0;
    p.line_segment([pos2(rect.left(), base), pos2(rect.right(), base)], Stroke::new(1.0_f32, alpha(color, 0.28)));
    let n = rect.width().floor() as usize;
    for x in 0..n {
        let cycle = (2.0 * x as f32 / n as f32).fract();
        let burst = |t: f32, level: f32, decay: f32| if t >= 0.0 { level * (1.0 - (-t / 0.012).exp()) * (-t / decay).exp() } else { 0.0 };
        let v = burst(cycle, 1.0, 0.11) + burst(cycle - 0.47, 0.5, 0.09);
        // A hiss is ragged.
        let rag = 0.75 + 0.25 * ((x * 7919) % 13) as f32 / 12.0;
        let h = (v * rag).min(1.0) * (rect.height() - 2.0);
        if h > 0.6 {
            let px = rect.left() + x as f32 + 0.5;
            p.line_segment([pos2(px, base), pos2(px, base - h)], Stroke::new(1.0_f32, color));
        }
    }
}

fn sequence_card(ui: &mut Ui, setter: &ParamSetter, params: &KSpaceParams, shared: &Shared, rect: Rect, seq: Seq) {
    let p = ui.painter().clone();
    card(&p, rect);
    card_title(&p, rect, "SEQUENCE");
    let scanning = shared.voices.load(Ordering::Relaxed) > 0;
    let x0 = rect.left() + 12.0;
    let inner = rect.width() - 24.0;
    let (kw, kh, gap) = ((inner - 6.0) / 2.0, 47.0, 5.0);
    let mut y = rect.top() + 38.0;
    for (family, members) in FAMILIES {
        caption(&p, pos2(x0 + 1.0, y + 8.0), Align2::LEFT_CENTER, family, INK_DIM);
        p.line_segment(
            [pos2(x0 + 10.0 + 6.6 * family.len() as f32, y + 8.5), pos2(rect.right() - 12.0, y + 8.5)],
            Stroke::new(1.0_f32, rgb(222, 227, 232)),
        );
        y += 18.0;
        for (i, &s) in members.iter().enumerate() {
            let info = s.info();
            let alone = members.len() == 1;
            let r = Rect::from_min_size(
                pos2(x0 + (i % 2) as f32 * (kw + 6.0), y + (i / 2) as f32 * (kh + gap)),
                vec2(if alone { inner } else { kw }, kh),
            );
            let resp = ui.interact(r, egui::Id::new(("kspace-seq", s as usize)), Sense::click());
            if resp.clicked() {
                set_norm(setter, &params.seq, s as usize as f32 / (N_SEQ - 1) as f32);
            }
            let (hovered, down) = (resp.hovered(), resp.is_pointer_button_down_on());
            resp.on_hover_text(format!("{}\n{}", info.name, info.aka));
            let on = s == seq;
            let color = if s == Seq::ColdHead { ICE } else { TEAL };
            if on {
                plate(&p, r, 6.0, mix(color, INK, 0.12), mix(color, Color32::WHITE, 0.10), mix(color, INK, 0.3));
                p.line_segment([r.left_top() + vec2(6.0, 1.5), r.right_top() + vec2(-6.0, 1.5)], Stroke::new(1.0_f32, Color32::from_black_alpha(40)));
            } else {
                if !down {
                    shadow(&p, r, 6.0, 4, 1, 42);
                }
                let (top, bottom) = if down {
                    (rgb(222, 227, 232), rgb(232, 236, 240))
                } else if hovered {
                    (Color32::WHITE, rgb(238, 241, 244))
                } else {
                    (rgb(253, 253, 254), rgb(228, 232, 237))
                };
                plate(&p, r, 6.0, top, bottom, if hovered { color } else { rgb(176, 184, 193) });
            }
            let (ink, mark) = if on { (Color32::WHITE, Color32::from_white_alpha(235)) } else { (INK, mix(color, INK, 0.15)) };
            text(&p, r.left_top() + vec2(10.0, 12.5), Align2::LEFT_CENTER, info.short, semibold(13.0), ink, 0.5);
            if on && scanning {
                let c = r.right_top() + vec2(-12.0, 13.0);
                halo(&p, c, 1.5, 7.0, Color32::from_white_alpha(150));
                p.circle_filled(c, 2.8, Color32::WHITE);
            }
            let area = Rect::from_min_max(pos2(r.left() + 9.0, r.bottom() - 24.0), pos2(r.right() - 9.0, r.bottom() - 6.0));
            match s {
                Seq::ColdHead => draw_cold_glyph(&p, area, mark),
                Seq::Spiral => draw_spiral_glyph(&p, area, mark),
                _ => draw_feel(&p, area, s, mark),
            }
        }
        y += ((members.len() + 1) / 2) as f32 * (kh + gap) + 3.0;
    }

    // What the selected sequence is.
    let info = seq.info();
    let note = Rect::from_min_max(pos2(x0, y + 2.0), rect.max - vec2(12.0, 10.0));
    p.line_segment([note.left_top(), note.right_top()], Stroke::new(1.0_f32, rgb(222, 227, 232)));
    text(&p, note.left_top() + vec2(0.0, 18.0), Align2::LEFT_CENTER, info.name, semibold(15.5), INK, 0.2);
    let galley = p.layout(info.aka.to_owned(), regular(12.5), INK_SOFT, note.width());
    let used = galley.size().y;
    p.galley(note.left_top() + vec2(0.0, 31.0), galley, INK_SOFT);
    let yy = note.top() + 44.0 + used;
    if yy < note.bottom() - 4.0 {
        caption(&p, pos2(note.left(), yy), Align2::LEFT_CENTER, "PITCH:", INK_DIM);
        // The two faces don't sit alike in their line boxes: this puts them on one baseline.
        text(&p, pos2(note.left() + 40.0, yy - 1.0), Align2::LEFT_CENTER, info.pitch_is, regular(12.5), TEAL_DARK, 0.0);
    }
}
