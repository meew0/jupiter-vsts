//! The editor.

mod sieve;
mod theme;
mod widgets;

use std::f32::consts::TAU;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use nih_plug::prelude::{Editor, Enum, EnumParam, Param, ParamSetter};
use nih_plug_egui::create_egui_editor;
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, Id, Pos2, Rect, Sense, Shape, StrokeKind, TextureHandle, TextureOptions, TextureWrapMode, Ui};

use crate::params::{IsonoeParams, KeyMode, MidiMode, MidiState, Shift};
use crate::scales::{landings, scale_name, NoteMode, PitchMap, Target, Timbre, CUSTOM_SCALE, MAX_LANDINGS, NOTE_NAMES};
use crate::shared::Shared;
use crate::styles::STYLES;
use sieve::Sieve;
use theme::*;
use widgets::*;

pub const WIDTH: u32 = 1060;
pub const HEIGHT: u32 = 726;

const MARGIN: f32 = 24.0;
const RIGHT: f32 = WIDTH as f32 - MARGIN;
const SIEVE: Rect = Rect { min: pos2(MARGIN, 64.0), max: pos2(RIGHT, 352.0) };
/// The row of main controls, and the detail below it.
const MAIN: Rect = Rect { min: pos2(MARGIN, 362.0), max: pos2(RIGHT, 500.0) };
const DETAIL: Rect = Rect { min: pos2(MARGIN, 520.0), max: pos2(RIGHT, 696.0) };

#[derive(Clone, Copy, PartialEq)]
enum Popup {
    None,
    Scales,
    Styles,
}

pub struct Gui {
    params: Arc<IsonoeParams>,
    shared: Arc<Shared>,
    sieve: Sieve,
    grain: Option<TextureHandle>,
    /// One line about whatever is under the pointer, shown along the bottom edge.
    hint: String,
    popup: Popup,
    /// Set on the frame a popup opens, so the click that opened it does not close it again.
    popup_fresh: bool,
    /// The note on the dial a move is being dragged from.
    dial_from: Option<usize>,
    /// The harmonics that are landing spots right now, if any.
    landing: Vec<(f32, f32)>,
}

pub fn create(params: Arc<IsonoeParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    let state = params.editor_state.clone();
    let gui = Gui { params, shared, sieve: Sieve::new(), grain: None, hint: String::new(), popup: Popup::None, popup_fresh: false, dial_from: None, landing: Vec::with_capacity(MAX_LANDINGS) };
    // Textures belong to one window: those kept from the last time the editor was open are dead
    // in a new one, and have to be made again.
    create_egui_editor(
        state,
        gui,
        |ctx, gui| {
            install(ctx);
            gui.grain = None;
            gui.sieve.forget_textures();
        },
        |ctx, setter, gui| gui.update(ctx, setter),
    )
}

/// A selector for an enum parameter.
fn choose<E: Enum + PartialEq + Copy + 'static>(ui: &mut Ui, setter: &ParamSetter, param: &EnumParam<E>, left: Pos2, size: f32, live: bool) -> Option<usize> {
    let names: Vec<String> = E::variants().iter().map(|s| s.to_string()).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let current = param.value().to_index();
    let (clicked, hovered, _) = selector(ui, param.name(), left, &refs, current, size, live);
    if let Some(i) = clicked {
        set(setter, param, E::from_index(i));
    }
    hovered
}

/// A line that ends in an arrowhead.
fn arrow_line(p: &egui::Painter, pts: Vec<Pos2>, width: f32, col: Color32) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let (tip, before) = (pts[n - 1], pts[n - 2]);
    let d = (tip - before).normalized();
    let side = vec2(-d.y, d.x);
    p.add(Shape::line(pts, stroke(width, col)));
    p.add(Shape::convex_polygon(vec![tip + d * 2.0, tip - d * 5.0 + side * 3.2, tip - d * 5.0 - side * 3.2], col, egui::Stroke::NONE));
}

impl Gui {
    fn tip(&mut self, resp: &egui::Response, text: &str) {
        if resp.hovered() || resp.dragged() {
            self.hint = text.to_string();
        }
    }

    fn update(&mut self, ctx: &egui::Context, setter: &ParamSetter) {
        self.hint.clear();
        let params = self.params.clone();
        let p = &*params;
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(PAPER)).show(ctx, |ui| {
            // Some tooth for the paper.
            let grain = self.grain.get_or_insert_with(|| ctx.load_texture("grain", grain(), TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::NEAREST }));
            let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH as f32, HEIGHT as f32));
            ui.painter().image(grain.id(), full, Rect::from_min_max(pos2(0.0, 0.0), pos2(WIDTH as f32 / 128.0, HEIGHT as f32 / 128.0)), Color32::WHITE);

            // The map as the engine sees it, MIDI included.
            let mut map = p.settings(&MidiState::default()).map;
            if p.midi_mode.value() != MidiMode::Off {
                map.allowed = self.shared.allowed.load(Ordering::Relaxed) as u16;
                map.exact = self.shared.exact();
            }

            match map.harmonic() {
                Some((set, timbre)) => landings(&set, &timbre, 140.0, &mut self.landing),
                None => self.landing.clear(),
            }

            self.header(ui, p, setter);
            let shared = self.shared.clone();
            let events = self.sieve.show(ui, SIEVE, p, &shared, &map, &self.landing, setter);
            if let Some(class) = events.toggled {
                toggle_note(p, setter, class);
            }
            if let Some(class) = events.rooted {
                set(setter, &p.root, class as i32);
            }
            if let Some(hint) = events.hint {
                self.hint = hint;
            }
            self.main_row(ui, p, setter, &map);
            self.detail(ui, p, setter, &map);

            let painter = ui.painter();
            painter.line_segment([pos2(MARGIN, 700.0), pos2(RIGHT, 700.0)], stroke(1.0, INK));
            if self.hint.is_empty() {
                line(painter, pos2(MARGIN, 713.0), "Drag a dial up or down; hold Shift for fine steps, double-click for its default.", italic(13.0), INK_FAINT, RIGHT - MARGIN);
            } else {
                // Long explanations are set a little smaller rather than cut short.
                let size = if width_of(painter, &self.hint, italic(13.0)) > RIGHT - MARGIN { 11.5 } else { 13.0 };
                line(painter, pos2(MARGIN, 713.0), &self.hint, italic(size), INK_SOFT, RIGHT - MARGIN);
            }
        });
        self.popups(ctx, p, setter);
        ctx.request_repaint();
    }

    fn header(&mut self, ui: &mut Ui, p: &IsonoeParams, setter: &ParamSetter) {
        let painter = ui.painter().clone();
        let r = text(&painter, pos2(MARGIN - 1.0, 31.0), Align2::LEFT_CENTER, "Isonoe", italic(34.0), INK, 0.0);
        caps(&painter, pos2(r.max.x + 14.0, 37.0), Align2::LEFT_CENTER, "a pitch remapper", 11.5, INK_SOFT);
        painter.line_segment([pos2(MARGIN, 54.0), pos2(RIGHT, 54.0)], stroke(1.0, INK));
        painter.line_segment([pos2(MARGIN, 57.0), pos2(RIGHT, 57.0)], stroke(1.0, RULE));

        // Styles.
        let current = p.ui.read().style.clone();
        let index = STYLES.iter().position(|s| s.name == current);
        let edited = index.map(|i| !STYLES[i].matches(p)).unwrap_or(true);
        let centre = WIDTH as f32 * 0.5;
        caps(&painter, pos2(centre, 12.0), Align2::CENTER_CENTER, "style", 11.0, INK_FAINT);
        let name_rect = Rect::from_center_size(pos2(centre, 33.0), vec2(176.0, 28.0));
        let resp = hit(ui, "style-name", name_rect);
        let hot = resp.hovered() || self.popup == Popup::Styles;
        let r = text(&painter, pos2(centre, 33.0), Align2::CENTER_CENTER, &current, italic(21.0), if edited { INK_SOFT } else { INK }, 0.0);
        if hot {
            painter.line_segment([pos2(r.min.x, r.max.y - 2.0), pos2(r.max.x, r.max.y - 2.0)], stroke(1.0, RED));
        }
        if edited {
            text(&painter, pos2(r.max.x + 4.0, r.min.y + 9.0), Align2::LEFT_CENTER, "*", body(14.0), RED, 0.0);
        }
        if resp.clicked() {
            self.open(Popup::Styles);
        }
        let about = index.map(|i| STYLES[i].about).unwrap_or("");
        self.tip(&resp, &format!("{about} Click to choose a style; styles leave the key, the map and the range as they are."));
        for (right, x) in [(false, centre - 108.0), (true, centre + 108.0)] {
            let resp = arrow(ui, ("style", right), pos2(x, 33.0), right);
            if resp.clicked() {
                let n = STYLES.len();
                let i = index.map(|i| (i + if right { 1 } else { n - 1 }) % n).unwrap_or(0);
                STYLES[i].apply(p, setter);
                p.ui.write().style = STYLES[i].name.to_string();
            }
            self.tip(&resp, if right { "Next style" } else { "Previous style" });
        }

        // Latency and the on switch.
        let sr = self.shared.sample_rate.load(Ordering::Relaxed).max(1) as f32;
        let latency = self.shared.latency.load(Ordering::Relaxed) as f32 / sr * 1000.0;
        let on = !p.bypass.value();
        let resp = switch(ui, "active", pos2(RIGHT - 50.0, 34.0), "active", on);
        if resp.clicked() {
            set(setter, &p.bypass, on);
        }
        self.tip(&resp, "Switches the processing off without changing the timing: the dry signal stays delayed to match.");
        let s = if latency < 0.05 { "no latency".to_string() } else { format!("{latency:.0} ms latency") };
        caps(&painter, pos2(RIGHT - 70.0, 33.0), Align2::RIGHT_CENTER, &s, 11.5, INK_SOFT);
    }

    fn open(&mut self, popup: Popup) {
        self.popup = if self.popup == popup { Popup::None } else { popup };
        self.popup_fresh = true;
    }

    /// The twelve notes on a circle: which ones sounds may land on, the root, and every move
    /// of the map as an arrow from one note to another.
    fn dial(&mut self, ui: &mut Ui, p: &IsonoeParams, setter: &ParamSetter, map: &PitchMap, c: Pos2, r: f32) {
        let painter = ui.painter().clone();
        let at = |class: usize, radius: f32| {
            let a = TAU * (class as f32 / 12.0 - 0.25);
            pos2(c.x + radius * a.cos(), c.y + radius * a.sin())
        };
        let lit = match &map.exact {
            Some(set) => set.classes(),
            None => map.allowed,
        };
        let root = p.root.value() as usize;
        let held = self.shared.held().classes();

        let resp = ui.interact(Rect::from_center_size(c, vec2(2.0 * r + 44.0, 2.0 * r + 44.0)), Id::new("dial"), Sense::click_and_drag());
        let near = |pos: Pos2, reach: f32| (0..12).map(|i| (i, (at(i, r) - pos).length().min((at(i, r + 13.0) - pos).length()))).filter(|x| x.1 < reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0);
        let pointer = resp.hover_pos().or(resp.interact_pointer_pos());
        let over = pointer.and_then(|pos| near(pos, 13.0));
        if resp.drag_started() {
            self.dial_from = ui.input(|i| i.pointer.press_origin()).and_then(|pos| near(pos, 13.0));
        }
        if resp.drag_stopped() {
            if let Some(from) = self.dial_from.take() {
                let by = match over {
                    Some(to) if to != from => {
                        let d = (to as i32 - from as i32).rem_euclid(12);
                        if d > 6 {
                            d - 12
                        } else {
                            d
                        }
                    }
                    _ => 0,
                };
                set(setter, &p.notes[from].route, by);
                if by != 0 {
                    set(setter, &p.notes[from].mode, KeyMode::Snap);
                }
            }
        }
        if let Some(class) = over {
            if resp.clicked() {
                toggle_note(p, setter, class);
            }
            if resp.secondary_clicked() {
                set(setter, &p.root, class as i32);
            }
            if self.dial_from.is_none() {
                self.hint = format!("{} — click to switch it as a landing note; drag to another note to send its sounds there (drag away to undo); right-click makes it the root.", NOTE_NAMES[class]);
            }
        } else if resp.hovered() {
            self.hint = "The key as a circle. Inked notes are landing notes, the red one is the root; arrows show where the sounds at other notes are sent.".to_string();
        }

        painter.circle_stroke(c, r, stroke(1.0, RULE));
        // Where the key sends notes by itself: a short stroke along the rim.
        for class in 0..12 {
            if map.mode[class] != NoteMode::Snap || map.route[class] != 0 {
                continue;
            }
            if let Target::To(dest) = map.resolve(60.0 + class as f32, None) {
                let by = dest - 60.0 - class as f32;
                if by != 0.0 && by.abs() <= 6.0 {
                    let pts = (0..=10).map(|i| {
                        let a = TAU * ((class as f32 + by * (0.18 + 0.62 * i as f32 / 10.0)) / 12.0 - 0.25);
                        pos2(c.x + r * a.cos(), c.y + r * a.sin())
                    });
                    arrow_line(&painter, pts.collect(), 1.2, INK_FAINT);
                }
            }
        }
        // The moves of the map: arrows across the circle.
        for class in 0..12 {
            let by = map.route[class] as i32;
            if by == 0 || map.mode[class] != NoteMode::Snap || self.dial_from == Some(class) {
                continue;
            }
            let (a, b) = (at(class, r), at((class as i32 + by).rem_euclid(12) as usize, r));
            let bend = c + ((a.to_vec2() + b.to_vec2()) * 0.5 - c.to_vec2()) * 0.45;
            let pts = (0..=16).map(|i| {
                let t = 0.1 + 0.76 * i as f32 / 16.0;
                let u = 1.0 - t;
                pos2(u * u * a.x + 2.0 * u * t * bend.x + t * t * b.x, u * u * a.y + 2.0 * u * t * bend.y + t * t * b.y)
            });
            arrow_line(&painter, pts.collect(), 1.4, INK);
        }
        if let (Some(from), Some(pos)) = (self.dial_from, pointer) {
            let to = over.filter(|&to| to != from).map(|to| at(to, r)).unwrap_or(pos);
            arrow_line(&painter, vec![at(from, r), to], 1.4, RED);
        }
        for class in 0..12 {
            let pos = at(class, r);
            let on = lit & (1 << class) != 0;
            let hot = over == Some(class);
            let moved = map.route[class] != 0 && map.mode[class] == NoteMode::Snap;
            if held & (1 << class) != 0 {
                painter.circle_filled(pos, 6.5, BLUE);
            } else if on && !moved {
                painter.circle_filled(pos, if class == root { 6.5 } else { 5.5 }, if class == root { RED } else { INK });
            } else {
                painter.circle_filled(pos, 4.5, PAPER_LIGHT);
                painter.circle_stroke(pos, 4.5, stroke(if on { 1.6 } else { 1.0 }, if on { INK } else { INK_FAINT }));
            }
            match map.mode[class] {
                NoteMode::Hold => {
                    painter.circle_stroke(pos, 8.5, stroke(1.2, BLUE));
                }
                NoteMode::Mute => {
                    painter.line_segment([pos + vec2(-6.0, -6.0), pos + vec2(6.0, 6.0)], stroke(1.4, RED));
                    painter.line_segment([pos + vec2(-6.0, 6.0), pos + vec2(6.0, -6.0)], stroke(1.4, RED));
                }
                NoteMode::Snap => {}
            }
            if hot {
                painter.circle_stroke(pos, 9.0, stroke(1.0, RED));
            }
            text(&painter, at(class, r + 15.5), Align2::CENTER_CENTER, NOTE_NAMES[class], if on { medium(12.0) } else { body(11.5) }, if hot { RED } else if on { INK } else { INK_FAINT }, 0.0);
        }
        if map.exact.is_some() || (p.midi_mode.value() != MidiMode::Off && held != 0) {
            caps(&painter, c, Align2::CENTER_CENTER, "midi", 12.0, BLUE);
        } else {
            text(&painter, pos2(c.x, c.y - 1.0), Align2::CENTER_CENTER, NOTE_NAMES[root], italic(25.0), INK, 0.0);
        }
    }

    fn main_row(&mut self, ui: &mut Ui, p: &IsonoeParams, setter: &ParamSetter, map: &PitchMap) {
        let painter = ui.painter().clone();
        let top = MAIN.min.y + 12.0;
        for x in [428.0, 644.0, 874.0] {
            painter.line_segment([pos2(x, MAIN.min.y + 4.0), pos2(x, MAIN.max.y - 2.0)], stroke(1.0, RULE));
        }

        // ---- Key ----
        self.dial(ui, p, setter, map, pos2(MARGIN + 68.0, MAIN.center().y + 2.0), 45.0);
        let x0 = 180.0;
        heading(ui, pos2(x0, top), "key", 412.0);
        let root = p.root.value();
        let y = top + 34.0;
        for (right, x) in [(false, x0 + 8.0), (true, x0 + 58.0)] {
            let resp = arrow(ui, ("root", right), pos2(x, y), right);
            if resp.clicked() {
                set(setter, &p.root, (root + if right { 1 } else { 11 }) % 12);
            }
            self.tip(&resp, "Moves the key up or down a semitone.");
        }
        let root_rect = Rect::from_center_size(pos2(x0 + 33.0, y), vec2(30.0, 24.0));
        let resp = drive(ui, root_rect, setter, &p.root, 140.0);
        text(&painter, pos2(root_rect.center().x, y - 1.0), Align2::CENTER_CENTER, NOTE_NAMES[root as usize], medium(18.0), INK, 0.0);
        self.tip(&resp, "The root of the key. Drag, scroll, or use the arrows.");

        let scale = p.scale.value() as usize;
        let scale_rect = Rect::from_min_max(pos2(x0 + 76.0, y - 14.0), pos2(412.0, y + 13.0));
        let resp = ui.interact(scale_rect, Id::new("scale-name"), Sense::click());
        let hot = resp.hovered() || self.popup == Popup::Scales;
        painter.line_segment([scale_rect.left_bottom(), scale_rect.right_bottom()], stroke(1.0, if hot { RED } else { INK }));
        // Long names are set smaller so that they stay clear of the arrow.
        let room = scale_rect.width() - 22.0;
        let size = [17.0, 16.0, 15.0, 14.0, 13.0].into_iter().find(|&s| width_of(&painter, scale_name(scale), italic(s)) <= room).unwrap_or(12.5);
        text(&painter, pos2(scale_rect.min.x + 2.0, y - 1.0), Align2::LEFT_CENTER, scale_name(scale), italic(size), INK, 0.0);
        let c = pos2(scale_rect.max.x - 8.0, y);
        painter.add(Shape::convex_polygon(vec![pos2(c.x - 4.0, c.y - 2.0), pos2(c.x + 4.0, c.y - 2.0), pos2(c.x, c.y + 3.0)], if hot { RED } else { INK }, egui::Stroke::NONE));
        if resp.clicked() {
            self.open(Popup::Scales);
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            if scroll != 0.0 {
                let n = CUSTOM_SCALE as i32;
                set(setter, &p.scale, (scale.min(CUSTOM_SCALE - 1) as i32 + if scroll < 0.0 { 1 } else { n - 1 }) % n);
            }
        }
        self.tip(&resp, "The scale. Click for the list, or scroll through it. Editing single notes turns it into Custom.");

        caps(&painter, pos2(x0 + 2.0, top + 76.0), Align2::LEFT_CENTER, "midi sets the notes", 11.0, INK_FAINT);
        if let Some(i) = choose(ui, setter, &p.midi_mode, pos2(x0 + 4.0, top + 99.0), 12.5, true) {
            self.hint = [
                "MIDI off: the key set here applies.",
                "MIDI scale: the notes you hold name the landing notes, in every octave. Play a chord and everything moves onto it.",
                "MIDI notes: only the exact notes you hold are landing notes, each with the harmonics set under Timbre. Play the sound like an instrument.",
            ][i]
                .to_string();
        }

        // ---- Shift ----
        let x0 = 444.0;
        heading(ui, pos2(x0, top), "shift", 628.0);
        caps(&painter, pos2(x0 + 2.0, top + 26.0), Align2::LEFT_CENTER, "moves what it hears", 11.0, INK_FAINT);
        if let Some(i) = choose(ui, setter, &p.shift, pos2(x0 + 4.0, top + 49.0), 13.0, true) {
            self.hint = [
                "Shift off: nothing is moved, only the resonators colour the sound. No latency.",
                "Partials: every partial moves to its own nearest landing note. Works on anything, noise included; chords take on the colour of the key.",
                "Notes: notes are recognised and moved whole, harmonics and all, so instruments keep their timbre. What is no note is kept, moved or removed (Sound, below).",
            ][i]
                .to_string();
        }
        let shifting = p.shift.value() != Shift::Off;
        caps(&painter, pos2(x0 + 2.0, top + 76.0), Align2::LEFT_CENTER, "in frames that are", 11.0, INK_FAINT);
        if let Some(i) = choose(ui, setter, &p.quality, pos2(x0 + 4.0, top + 99.0), 11.5, shifting) {
            self.hint = [
                "Tight: short frames. Crisp attacks and 21 ms latency, but low notes close together blur.",
                "Even: one medium frame length throughout, 43 ms latency.",
                "Detailed: long frames for low sounds, short for high ones. Tells chords apart and keeps the treble crisp; 85 ms latency.",
                "Deep: the longest frames, for dense or low material. 171 ms latency.",
            ][i]
                .to_string();
        }

        // ---- Resonate ----
        let x0 = 660.0;
        heading(ui, pos2(x0, top), "resonate", 858.0);
        let resp = big_knob(ui, setter, &p.resonance, pos2(x0 + 46.0, top + 62.0), "resonance");
        self.tip(&resp, "How much of the sound is replaced by resonators ringing on the landing notes. They turn hits and noise into pitch, and add a tail in key.");
        let live = p.resonance.value() > 0.0;
        // The kind of resonator, with its decay centred beneath.
        let column = x0 + 146.0;
        let wide = caps_width(&painter, "modal", 12.5) + caps_width(&painter, "string", 12.5) + 15.0;
        if let Some(i) = choose(ui, setter, &p.body, pos2(column - wide * 0.5, top + 32.0), 12.5, live) {
            self.hint = ["Modal: every resonator rings on one pure tone, like glass or a bell.", "String: every resonator rings on a note and its harmonics, like a sympathetic string."][i].to_string();
        }
        let resp = knob(ui, setter, &p.decay, pos2(column, top + 54.0), 60.0, "decay", false, live);
        self.tip(&resp, "How long the resonators ring (measured at middle C).");

        // ---- Output ----
        let x0 = 890.0;
        heading(ui, pos2(x0, top), "output", RIGHT);
        let resp = big_knob(ui, setter, &p.mix, pos2(x0 + 46.0, top + 62.0), "amount");
        self.tip(&resp, "Blend between the untouched signal and the remapped one. The untouched signal is delayed to stay in time.");
        let resp = knob(ui, setter, &p.gain, pos2(x0 + 118.0, top + 24.0), 56.0, "level", false, true);
        self.tip(&resp, "Output level.");
        let resp = switch(ui, "limiter", pos2(x0 + 97.0, top + 108.0), "limit", p.limiter.value());
        if resp.clicked() {
            set(setter, &p.limiter, !p.limiter.value());
        }
        self.tip(&resp, "A safety limiter on the output, for when a resonance takes off.");
    }

    fn detail(&mut self, ui: &mut Ui, p: &IsonoeParams, setter: &ParamSetter, map: &PitchMap) {
        let painter = ui.painter().clone();
        painter.line_segment([pos2(MARGIN, DETAIL.min.y - 4.0), pos2(RIGHT, DETAIL.min.y - 4.0)], stroke(1.0, INK));
        // The timbre only matters while MIDI names exact notes; otherwise its leaf is shut.
        let timbre_open = p.midi_mode.value() == MidiMode::Notes;
        let tab = match p.ui.read().tab.min(2) {
            2 if !timbre_open => 0,
            tab => tab,
        };
        // Two leaves of the same sheet.
        let mut x = MARGIN;
        for (i, name) in ["Sound", "Map", "Timbre"].into_iter().enumerate() {
            let on = tab == i;
            let w = [68.0, 56.0, 76.0][i];
            let rect = Rect::from_min_size(pos2(x, DETAIL.min.y - 4.0), vec2(w, 26.0));
            let resp = hit(ui, ("tab", i), rect);
            if i == 2 && !timbre_open {
                text(&painter, pos2(rect.center().x, rect.center().y - 1.0), Align2::CENTER_CENTER, name, italic(16.0), RULE, 0.0);
                self.tip(&resp, "Timbre: the harmonics that stand on each note played over MIDI. Available once midi is set to notes (under Key).");
                x += w;
                continue;
            }
            if on {
                painter.rect_filled(rect, 0.0, INK);
            }
            text(&painter, pos2(rect.center().x, rect.center().y - 1.0), Align2::CENTER_CENTER, name, italic(16.0), if on { PAPER_LIGHT } else if resp.hovered() { RED } else { INK_SOFT }, 0.0);
            if resp.clicked() {
                p.ui.write().tab = i;
            }
            self.tip(&resp, ["Sound: how the sound is treated on its way to the landing notes.", "Map: where the sounds at each note go, note by note.", "Timbre: the harmonics that stand on each note played over MIDI."][i]);
            x += w;
        }
        match tab {
            0 => self.sound(ui, p, setter),
            1 => self.map(ui, p, setter, map),
            _ => self.timbre(ui, p, setter),
        }
    }

    fn sound(&mut self, ui: &mut Ui, p: &IsonoeParams, setter: &ParamSetter) {
        let painter = ui.painter().clone();
        let head = DETAIL.min.y + 42.0;
        let (row1, row2) = (DETAIL.min.y + 54.0, DETAIL.min.y + 114.0);
        let step = 72.0;
        let gap = 18.0;
        let shifting = p.shift.value() != Shift::Off;
        let notes = p.shift.value() == Shift::Notes;
        let ringing = p.resonance.value() > 0.0;

        let x0 = MARGIN;
        heading(ui, pos2(x0, head), "shift", x0 + 4.0 * step - 6.0);
        let col = |i: usize| x0 + step * (i as f32 + 0.5) - 4.0;
        macro_rules! k {
            ($param:expr, $x:expr, $y:expr, $name:literal, $bipolar:expr, $live:expr, $tip:literal) => {{
                let resp = knob(ui, setter, &$param, pos2($x, $y), step, $name, $bipolar, $live);
                self.tip(&resp, $tip);
            }};
        }
        k!(p.feel, col(0), row1, "feel", false, shifting, "How much of a sound's own wavering around its note survives. At 0 everything sits dead on the note; higher keeps vibrato and drift.");
        k!(p.threshold, col(1), row1, "threshold", false, shifting, "Sounds closer than this to a landing note are not touched at all. Raise it to correct only what is clearly off.");
        k!(p.glide, col(2), row1, "glide", false, shifting, "New sounds slide from their own pitch to the landing note over this time, and from note to note when the map changes.");
        k!(p.onset, col(3), row1, "attack", false, shifting, "A new sound is left where it is for this long before it is moved, which keeps attacks sharp. Keep it at 0 for noise and drums.");
        k!(p.purify, col(0), row2, "purify", true, shifting, "At the centre nothing is removed. To the right, the noise between partials goes and only lasting tones remain; to the left, the tones go and the noise stays.");
        k!(p.focus, col(1), row2, "focus", false, shifting, "Keeps only the strongest partials. Turned up, a few pure tones stand in for the whole sound.");
        k!(p.transpose, col(2), row2, "transpose", true, shifting, "Shifts the sound before it is mapped. On unpitched material, sweep it to find the spot where the result sounds best.");
        k!(p.voices, col(3), row2, "voices", false, notes, "In Notes mode, how many notes are followed at once.");

        let x0 = x0 + 4.0 * step + gap;
        heading(ui, pos2(x0, head), "resonate", x0 + 2.0 * step - 6.0);
        let col = |i: usize| x0 + step * (i as f32 + 0.5) - 4.0;
        k!(p.damping, col(0), row1, "damping", false, ringing, "How much sooner high notes die away than low ones, as on real instruments. At 0 every note rings equally long.");
        k!(p.tone, col(1), row1, "tone", true, ringing, "Tilts the resonators darker or brighter.");
        k!(p.spread, col(0), row2, "spread", false, ringing, "Spreads the resonating notes across the stereo field.");

        let x0 = x0 + 2.0 * step + gap;
        heading(ui, pos2(x0, head), "shape", x0 + 2.0 * step - 6.0);
        let col = |i: usize| x0 + step * (i as f32 + 0.5) - 4.0;
        k!(p.morph, col(0), row1, "morph", false, true, "Gives the result the loudness of the source, frequency by frequency, while keeping its new colour: attacks and tails follow the source again. Adds 21 ms latency.");
        k!(p.gate, col(1), row1, "gate level", false, p.gate_on.value(), "Where the source is quieter than this, the result is silenced, frequency by frequency. Cuts rings short when the source stops.");
        let resp = switch(ui, "gate", pos2(col(1) - 22.0, row2 + 22.0), "gate", p.gate_on.value());
        if resp.clicked() {
            set(setter, &p.gate_on, !p.gate_on.value());
        }
        self.tip(&resp, "Switches the gate on. Adds 21 ms latency.");

        let x0 = x0 + 2.0 * step + gap;
        heading(ui, pos2(x0, head), "tuning", x0 + 2.0 * step - 6.0);
        let col = |i: usize| x0 + step * (i as f32 + 0.5) - 4.0;
        k!(p.reference, col(0), row1, "a =", true, true, "The frequency of A. Set it to the tuning of the material; sounds are judged and placed against it.");
        k!(p.tune, col(1), row1, "offset", true, true, "Moves everything that is remapped off the grid by this much, to match a recording that is itself off.");
        caps(&painter, pos2(x0 + 2.0, row2 + 10.0), Align2::LEFT_CENTER, "what is no note is", 11.0, if notes { INK_FAINT } else { RULE });
        if let Some(i) = choose(ui, setter, &p.leftover, pos2(x0 + 4.0, row2 + 32.0), 12.5, notes) {
            self.hint = [
                "Keep: in Notes mode, what belongs to no note (drums, breath, noise, attacks) passes untouched.",
                "Snap: in Notes mode, what belongs to no note is moved partial by partial.",
                "Mute: in Notes mode, what belongs to no note is removed, leaving only the notes.",
            ][i]
                .to_string();
        }

        let x0 = x0 + 2.0 * step + gap;
        heading(ui, pos2(x0, head), "range", RIGHT);
        let col = |i: usize| x0 + step * (i as f32 + 0.5) - 4.0;
        k!(p.lo, col(0), row1, "low edge", false, true, "Sounds below this are not remapped. The same as the left edge in the chart.");
        k!(p.hi, col(1), row1, "high edge", false, true, "Sounds above this are not remapped. The same as the right edge in the chart.");
        caps(&painter, pos2(x0 + 2.0, row2 + 10.0), Align2::LEFT_CENTER, "what is outside it will", 11.0, INK_FAINT);
        if let Some(i) = choose(ui, setter, &p.outside, pos2(x0 + 4.0, row2 + 32.0), 12.5, true) {
            self.hint = ["Pass: what lies outside the range goes through untouched.", "Mute: what lies outside the range is removed."][i].to_string();
        }
    }

    /// The harmonics that stand on every note played over MIDI: the tone, drawn as its
    /// spectrum, and the four dials that shape it.
    fn timbre(&mut self, ui: &mut Ui, p: &IsonoeParams, setter: &ParamSetter) {
        let painter = ui.painter().clone();
        let timbre = Timbre { count: p.harmonics.value() as u8, slope: p.harm_slope.value(), even: p.harm_even.value(), stretch: p.harm_stretch.value(), force: p.harm_force.value() };
        let top = DETAIL.min.y;

        text(&painter, pos2(MARGIN + 216.0, top + 9.0), Align2::LEFT_CENTER, "Each note held stands for a whole tone: the sound is sifted onto its harmonics.", italic(13.0), INK_SOFT, 0.0);

        // The tone as a spectrum: one stroke per harmonic, placed by pitch above the note.
        let chart = Rect::from_min_max(pos2(MARGIN + 6.0, top + 58.0), pos2(650.0, DETAIL.max.y - 24.0));
        let octaves = 5.4;
        let x_of = |semis: f32| chart.min.x + 10.0 + (chart.width() - 20.0) * semis / (12.0 * octaves);
        painter.line_segment([chart.left_bottom(), chart.right_bottom()], stroke(1.0, INK));
        for octave in 0..=5 {
            let x = x_of(12.0 * octave as f32);
            painter.line_segment([pos2(x, chart.max.y), pos2(x, chart.max.y + 5.0)], stroke(1.0, INK));
            let name = if octave == 0 { "the note".to_string() } else { format!("{octave} oct. above") };
            text(&painter, pos2(x + 4.0, chart.max.y + 11.0), Align2::LEFT_CENTER, &name, italic(11.5), INK_FAINT, 0.0);
        }
        for db in [0.0, -12.0, -24.0] {
            let y = chart.max.y - chart.height() * (db + 36.0) / 42.0;
            painter.line_segment([pos2(chart.min.x, y), pos2(chart.max.x, y)], stroke(1.0, RULE_SOFT));
            text(&painter, pos2(chart.max.x + 5.0, y), Align2::LEFT_CENTER, &format!("{db:.0} dB"), italic(11.0), INK_FAINT, 0.0);
        }
        for h in 1..=timbre.count.max(1) as usize {
            let x = x_of(timbre.pitch(h));
            if x > chart.max.x - 4.0 {
                break;
            }
            let db = 20.0 * timbre.weight(h).max(1e-4).log10();
            let height = chart.height() * ((db + 36.0) / 42.0).clamp(0.0, 1.0);
            let ink = if h == 1 { INK } else { RED };
            painter.line_segment([pos2(x, chart.max.y), pos2(x, chart.max.y - height.max(1.5))], stroke(if h == 1 { 3.5 } else { 2.5 }, ink));
            if h <= 8 || h % 4 == 0 {
                text(&painter, pos2(x, chart.max.y - height - 8.0), Align2::CENTER_CENTER, &h.to_string(), medium(10.5), INK_SOFT, 0.0);
            }
        }

        let x0 = 716.0;
        painter.line_segment([pos2(x0 - 18.0, top + 28.0), pos2(x0 - 18.0, DETAIL.max.y - 4.0)], stroke(1.0, RULE));
        heading(ui, pos2(x0, top + 42.0), "timbre", RIGHT);
        let step = 80.0;
        let col = |i: usize| x0 + step * (i as f32 + 0.5) - 4.0;
        let (row1, row2) = (top + 54.0, top + 114.0);
        macro_rules! k {
            ($param:expr, $x:expr, $y:expr, $name:literal, $bipolar:expr, $tip:literal) => {{
                let resp = knob(ui, setter, &$param, pos2($x, $y), step, $name, $bipolar, true);
                self.tip(&resp, $tip);
            }};
        }
        k!(p.harmonics, col(0), row1, "harmonics", false, "How many harmonics each note has, the note itself included. At 1 everything lands on the note alone; what lies above the last harmonic is removed.");
        k!(p.harm_slope, col(1), row1, "slope", true, "How fast the harmonics fall away: to the right the tone grows duller, to the left brighter. With strength up, try -6 dB per octave, the balance of a sawtooth.");
        k!(p.harm_force, col(2), row1, "strength", false, "How strongly the timbre is pressed onto the sound. At 0 a harmonic only gets what the sound has near it, which is often little; turned up, the harmonics take the levels drawn here whatever the sound is like.");
        k!(p.harm_even, col(0), row2, "even", false, "The level of the even harmonics. Turned down, the tone grows hollow, like a clarinet or a square wave.");
        k!(p.harm_stretch, col(1), row2, "stretch", true, "At 100 % harmonics sit at whole multiples. Above, they are pulled apart like a bell's or a stiff string's; below, pushed together.");
    }

    fn map(&mut self, ui: &mut Ui, p: &IsonoeParams, setter: &ParamSetter, map: &PitchMap) {
        let painter = ui.painter().clone();
        let x0 = 150.0;
        let step = 52.0;
        let top = DETAIL.min.y + 10.0;
        let zero = top + 88.0;
        let unit = 5.0;
        let label = |y: f32, s: &str| {
            text(&painter, pos2(MARGIN, y - 1.0), Align2::LEFT_CENTER, s, italic(13.5), INK_SOFT, 0.0);
        };
        label(top + 38.0, "Sounds at");
        label(zero, "are moved by");
        label(top + 136.0, "and land on");
        label(top + 156.0, "or else");
        painter.line_segment([pos2(x0 - 14.0, zero), pos2(x0 + 12.0 * step - 14.0, zero)], stroke(1.0, RULE));

        for class in 0..12 {
            let cx = x0 + step * class as f32 + 12.0;
            let note = &p.notes[class];
            let mode = map.mode[class];
            let route = note.route.value();
            let lit = map.class_allowed(class as i32);
            let is_root = class == p.root.value() as usize;

            // The note itself: click to allow or disallow landing on it.
            let name_rect = Rect::from_center_size(pos2(cx, top + 38.0), vec2(32.0, 22.0));
            let resp = hit(ui, ("map-name", class), name_rect);
            if lit {
                painter.rect_filled(name_rect, 2.0, if is_root { RED } else { INK });
            } else {
                painter.rect_stroke(name_rect, 2.0, stroke(1.0, if resp.hovered() { INK } else { RULE }), StrokeKind::Inside);
            }
            text(&painter, pos2(cx, top + 37.0), Align2::CENTER_CENTER, NOTE_NAMES[class], medium(13.5), if lit { PAPER_LIGHT } else { INK_SOFT }, 0.0);
            if resp.clicked() {
                toggle_note(p, setter, class);
            }
            self.tip(&resp, "Click to let sounds land on this note or keep them off it.");

            // Where sounds at this note are sent: drag the handle up or down.
            let track = Rect::from_min_max(pos2(cx - 20.0, zero - 7.0 * unit), pos2(cx + 20.0, zero + 7.0 * unit));
            let resp = ui.interact(track, Id::new(("map-route", class)), Sense::click_and_drag());
            if resp.drag_started() {
                setter.begin_set_parameter(&note.route);
            }
            if resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    setter.set_parameter(&note.route, (((zero - pos.y) / unit).round() as i32).clamp(-6, 6));
                }
            }
            if resp.drag_stopped() {
                setter.end_set_parameter(&note.route);
            }
            if resp.double_clicked() {
                set(setter, &note.route, 0);
            }
            let hot = resp.hovered() || resp.dragged();
            for s in -6..=6 {
                let w = if s == 0 { 0.0 } else if s % 6 == 0 { 4.0 } else { 2.5 };
                painter.line_segment([pos2(cx - w, zero - s as f32 * unit), pos2(cx + w, zero - s as f32 * unit)], stroke(1.0, if hot { INK_SOFT } else { RULE }));
            }
            // Where the sound ends up, by the map as a whole.
            let target = map.resolve(60.0 + class as f32, None);
            let moved = match target {
                Target::To(d) => (d - 60.0 - class as f32).round() as i32,
                _ => 0,
            };
            let active = mode == NoteMode::Snap;
            let ink = if !active { INK_FAINT } else if route != 0 { RED } else { INK };
            let y = zero - moved.clamp(-7, 7) as f32 * unit;
            if moved != 0 {
                painter.line_segment([pos2(cx, zero), pos2(cx, y)], stroke(1.5, ink));
            }
            if route != 0 {
                painter.circle_filled(pos2(cx, y), 4.5, ink);
            } else {
                painter.circle_filled(pos2(cx, y), 4.5, PAPER_LIGHT);
                painter.circle_stroke(pos2(cx, y), 4.0, stroke(1.4, ink));
            }
            if hot {
                painter.circle_stroke(pos2(cx, y), 8.0, stroke(1.0, RED));
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            self.tip(&resp, "Drag to send sounds at this note somewhere else, up to six semitones either way. A hollow handle is where the key sends them by itself. Double-click to clear.");

            // The landing note, and the three ways of treating this note.
            let (word, col) = match (mode, target) {
                (NoteMode::Snap, Target::To(d)) => (NOTE_NAMES[(d as i32).rem_euclid(12) as usize], if route != 0 { RED } else if moved != 0 { INK } else { INK_FAINT }),
                _ => ("—", INK_FAINT),
            };
            text(&painter, pos2(cx, top + 135.0), Align2::CENTER_CENTER, word, medium(13.5), col, 0.0);
            let (name, col) = match note.mode.value() {
                KeyMode::Snap => ("move", INK_FAINT),
                KeyMode::Hold => ("hold", BLUE),
                KeyMode::Mute => ("mute", RED),
            };
            let rect = Rect::from_center_size(pos2(cx, top + 156.0), vec2(44.0, 18.0));
            let resp = hit(ui, ("map-mode", class), rect);
            let r = caps(&painter, pos2(cx, top + 155.0), Align2::CENTER_CENTER, name, 12.0, if resp.hovered() && col == INK_FAINT { INK } else { col });
            if resp.hovered() {
                painter.line_segment([pos2(r.min.x, r.max.y - 1.0), pos2(r.max.x, r.max.y - 1.0)], stroke(1.0, INK));
            }
            if resp.clicked() {
                set(setter, &note.mode, match note.mode.value() {
                    KeyMode::Snap => KeyMode::Hold,
                    KeyMode::Hold => KeyMode::Mute,
                    KeyMode::Mute => KeyMode::Snap,
                });
            }
            self.tip(&resp, "Click to step through: move (sounds at this note follow the map), hold (they are left exactly as they are), mute (they are removed, harmonics included in Notes mode).");
        }

        // Rules that apply to the whole map.
        let x0 = 796.0;
        painter.line_segment([pos2(x0 - 16.0, DETAIL.min.y + 6.0), pos2(x0 - 16.0, DETAIL.max.y - 4.0)], stroke(1.0, RULE));
        heading(ui, pos2(x0, top + 14.0), "rules", RIGHT);
        caps(&painter, pos2(x0 + 2.0, top + 38.0), Align2::LEFT_CENTER, "between two landing notes, go", 11.0, INK_FAINT);
        if let Some(i) = choose(ui, setter, &p.rounding, pos2(x0 + 4.0, top + 60.0), 12.5, true) {
            self.hint = [
                "Nearest: a sound between two landing notes goes to the closer one.",
                "Up: a sound between two landing notes always goes to the higher one.",
                "Down: a sound between two landing notes always goes to the lower one.",
                "Smart: like nearest, but a sound that is already being sent to a note stays with it until another is clearly closer. Fewer jumps on wavering material.",
            ][i]
                .to_string();
        }
        let midi = p.midi_mode.value() != MidiMode::Off;
        caps(&painter, pos2(x0 + 2.0, top + 88.0), Align2::LEFT_CENTER, "with no midi key held, be", 11.0, if midi { INK_FAINT } else { RULE });
        if let Some(i) = choose(ui, setter, &p.midi_idle, pos2(x0 + 4.0, top + 110.0), 12.5, midi) {
            self.hint = [
                "Key: while no MIDI key is held, the key set on the panel applies.",
                "Latch: the notes played last stay in force until new ones are played.",
                "Dry: while no MIDI key is held, the signal passes unprocessed.",
                "Silent: while no MIDI key is held, nothing is heard. The keys gate the sound.",
            ][i]
                .to_string();
        }
        // Rotate and clear.
        for (right, x) in [(false, x0 + 8.0), (true, x0 + 84.0)] {
            let resp = arrow(ui, ("rotate", right), pos2(x, top + 150.0), right);
            if resp.clicked() {
                let moves: Vec<i32> = (0..12).map(|i| p.notes[i].route.value()).collect();
                let modes: Vec<KeyMode> = (0..12).map(|i| p.notes[i].mode.value()).collect();
                for i in 0..12 {
                    let from = if right { (i + 11) % 12 } else { (i + 1) % 12 };
                    set(setter, &p.notes[i].route, moves[from]);
                    set(setter, &p.notes[i].mode, modes[from]);
                }
            }
            self.tip(&resp, "Rotates the moves and modes one note along, to try the same map against the material a semitone over.");
        }
        caps(&painter, pos2(x0 + 46.0, top + 149.0), Align2::CENTER_CENTER, "rotate", 12.0, INK_SOFT);
        let rect = Rect::from_min_size(pos2(x0 + 122.0, top + 139.0), vec2(84.0, 22.0));
        let resp = hit(ui, "map-reset", rect);
        painter.rect(rect, 2.0, if resp.hovered() { INK } else { Color32::TRANSPARENT }, stroke(1.0, INK), StrokeKind::Inside);
        caps(&painter, pos2(rect.center().x, rect.center().y - 1.0), Align2::CENTER_CENTER, "clear map", 12.0, if resp.hovered() { PAPER_LIGHT } else { INK });
        if resp.clicked() {
            for note in &p.notes {
                set(setter, &note.route, 0);
                set(setter, &note.mode, KeyMode::Snap);
            }
        }
        self.tip(&resp, "Removes every move and sets every note back to move. The key stays.");
    }

    fn popups(&mut self, ctx: &egui::Context, p: &IsonoeParams, setter: &ParamSetter) {
        if self.popup == Popup::None {
            return;
        }
        let (pos, size, count, cols) = match self.popup {
            Popup::Scales => (pos2(256.0, 428.0), vec2(3.0 * 156.0 + 16.0, 11.0 * 23.0 + 16.0), CUSTOM_SCALE + 1, 3),
            _ => (pos2(WIDTH as f32 * 0.5 - 260.0, 54.0), vec2(520.0, STYLES.len() as f32 * 40.0 + 16.0), STYLES.len(), 1),
        };
        let popup = self.popup;
        let mut close = false;
        let area = egui::Area::new(Id::new("popup")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::click());
            let painter = ui.painter().clone();
            // A slip of paper laid on the sheet.
            painter.rect_filled(rect.translate(vec2(4.0, 4.0)), 0.0, alpha(INK, 0.18));
            painter.rect(rect, 0.0, PAPER_LIGHT, stroke(1.0, INK), StrokeKind::Inside);
            let rows = count.div_ceil(cols);
            for i in 0..count {
                match popup {
                    Popup::Scales => {
                        let cell = Rect::from_min_size(pos2(rect.min.x + 8.0 + (i / rows) as f32 * 156.0, rect.min.y + 8.0 + (i % rows) as f32 * 23.0), vec2(156.0, 23.0));
                        let resp = ui.interact(cell, Id::new(("scale", i)), Sense::click());
                        let on = p.scale.value() as usize == i;
                        if resp.hovered() {
                            painter.rect_filled(cell, 0.0, INK);
                        }
                        text(&painter, pos2(cell.min.x + 10.0, cell.center().y - 1.0), Align2::LEFT_CENTER, scale_name(i), if on { medium(14.0) } else { body(14.0) }, if resp.hovered() { PAPER_LIGHT } else if on { RED } else { INK }, 0.0);
                        if resp.clicked() {
                            if i == CUSTOM_SCALE {
                                make_custom(p, setter);
                            } else {
                                set(setter, &p.scale, i as i32);
                            }
                            close = true;
                        }
                    }
                    _ => {
                        let style = &STYLES[i];
                        let cell = Rect::from_min_size(pos2(rect.min.x + 8.0, rect.min.y + 8.0 + i as f32 * 40.0), vec2(size.x - 16.0, 40.0));
                        let resp = ui.interact(cell, Id::new(("style", i)), Sense::click());
                        let on = p.ui.read().style == style.name;
                        if resp.hovered() {
                            painter.rect_filled(cell, 0.0, INK);
                        }
                        text(&painter, pos2(cell.min.x + 10.0, cell.min.y + 12.0), Align2::LEFT_CENTER, style.name, italic(16.0), if resp.hovered() { PAPER_LIGHT } else if on { RED } else { INK }, 0.0);
                        text(&painter, pos2(cell.min.x + 10.0, cell.min.y + 29.0), Align2::LEFT_CENTER, style.about, body(12.0), if resp.hovered() { RULE_SOFT } else { INK_SOFT }, 0.0);
                        if resp.clicked() {
                            style.apply(p, setter);
                            p.ui.write().style = style.name.to_string();
                            close = true;
                        }
                    }
                }
            }
        });
        // A click anywhere else closes the popup.
        let outside = ctx.input(|i| i.pointer.any_click() && i.pointer.interact_pos().map(|pos| !area.response.rect.contains(pos)).unwrap_or(false));
        if close || (outside && !self.popup_fresh) || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.popup = Popup::None;
        }
        self.popup_fresh = false;
    }
}

/// Copies the notes of the current scale to the twelve switches and makes those the scale.
fn make_custom(p: &IsonoeParams, setter: &ParamSetter) {
    if p.scale.value() as usize != CUSTOM_SCALE {
        let mask = p.key_mask();
        for (i, note) in p.notes.iter().enumerate() {
            set(setter, &note.on, mask & (1 << i) != 0);
        }
        set(setter, &p.scale, CUSTOM_SCALE as i32);
    }
}

fn toggle_note(p: &IsonoeParams, setter: &ParamSetter, class: usize) {
    let on = p.key_mask() & (1 << class) != 0;
    make_custom(p, setter);
    set(setter, &p.notes[class].on, !on);
}
