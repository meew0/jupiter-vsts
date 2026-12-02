//! The editor.

mod chart;
mod kit;
mod theme;

use std::sync::Arc;

use nih_plug::prelude::{Editor, Enum, EnumParam, Param, ParamSetter};
use nih_plug_egui::create_egui_editor;
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, Id, Rect, Sense, Shape, StrokeKind, TextureHandle, TextureOptions, TextureWrapMode, Ui};

use crate::dsp::curve::{Curve, Law, Profile, Steps, F_MIN, OCTAVES, POINTS};
use crate::dsp::{Mode, Settings};
use crate::params::{note_name, AnankeParams, LawParam, MidiState, ModeParam, SpacingParam, StepsParam, CUSTOM_SCALE, NOTE_NAMES, SCALES};
use crate::scenes::SCENES;
use crate::shared::Shared;
use chart::{Chart, ZOOMS};
use kit::*;
use theme::*;

pub const WIDTH: u32 = 1120;
pub const HEIGHT: u32 = 744;

const MARGIN: f32 = 22.0;
const RIGHT: f32 = WIDTH as f32 - MARGIN;
const TABS_Y: f32 = 84.0;
const CHART: Rect = Rect { min: pos2(MARGIN, 104.0), max: pos2(RIGHT, 486.0) };
const PANELS_TOP: f32 = 500.0;
const PANELS_BOTTOM: f32 = 706.0;
/// The widths of the five panels; with four gaps of 10 they fill the width.
const PANEL_WIDTHS: [f32; 5] = [234.0, 200.0, 212.0, 200.0, 190.0];

const LAW_ABOUT: [&str; 8] = [
    "Whistler: delay falls as 1/√f. Lightning heard through the magnetosphere, and bending waves in ice, plates and bars. Highs first.",
    "Nose: the whistler law with its gyrofrequency term. One frequency arrives first and both sides trail behind it.",
    "Pulsar: delay falls as 1/f². A radio pulse through interstellar gas: nearly all of the delay is in the lows.",
    "Pipe: a waveguide above its cutoff. Everything arrives together except what lies just above the cutoff, which crawls.",
    "Spring: a helical spring below its transition frequency. Lows first, and ever slower towards the transition.",
    "Swell: delay grows with f, as for waves on deep water. Lows first.",
    "Even: the same time for every octave. No medium's law, but the musical one.",
    "Drawn: your own curve. Coming from another law, drawing starts from that law's curve.",
];

pub struct Gui {
    params: Arc<AnankeParams>,
    shared: Arc<Shared>,
    chart: Chart,
    grain: Option<TextureHandle>,
    /// One line about whatever is under the pointer, shown along the bottom edge.
    hint: String,
    scenes_open: bool,
    /// Set on the frame the popup opens, so the click that opened it does not close it again.
    popup_fresh: bool,
}

pub fn create(params: Arc<AnankeParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    let state = params.editor_state.clone();
    let gui = Gui { params, shared, chart: Chart::new(), grain: None, hint: String::new(), scenes_open: false, popup_fresh: false };
    // Textures belong to one window: those kept from the last time the editor was open are dead
    // in a new one, and have to be made again.
    create_egui_editor(
        state,
        gui,
        |ctx, gui| {
            install(ctx);
            gui.grain = None;
            gui.chart.forget_textures();
        },
        |ctx, setter, gui| gui.update(ctx, setter),
    )
}

/// A row of choices for an enum parameter. Gives the index under the pointer, if any.
fn choose<E: Enum + PartialEq + Copy + 'static>(ui: &mut Ui, setter: &ParamSetter, param: &EnumParam<E>, rect: Rect, names: &[&str], live: bool) -> Option<usize> {
    let (clicked, hovered) = segmented(ui, param.name(), rect, names, param.value().to_index(), live);
    if let Some(i) = clicked {
        set(setter, param, E::from_index(i));
    }
    hovered
}

/// The left edges of the five panels.
fn panel_rects() -> [Rect; 5] {
    let mut x = MARGIN;
    PANEL_WIDTHS.map(|w| {
        let rect = Rect::from_min_max(pos2(x, PANELS_TOP), pos2(x + w, PANELS_BOTTOM));
        x += w + 10.0;
        rect
    })
}

impl Gui {
    fn tip(&mut self, resp: &egui::Response, text: &str) {
        if resp.hovered() || resp.dragged() {
            self.hint = text.to_string();
        }
    }

    /// The settings as the engine has them, as far as the editor can know: with the tempo and
    /// the notes the audio thread reports.
    fn settings(&self) -> Settings {
        let p = &*self.params;
        let drawn = p.drawn_points().unwrap_or(Curve::default().drawn);
        let mut s = p.settings(&MidiState::default(), self.shared.tempo(), &drawn);
        let (notes, count) = self.shared.notes();
        if count > 0 {
            s.notes = notes;
            s.count = count;
        }
        s
    }

    fn update(&mut self, ctx: &egui::Context, setter: &ParamSetter) {
        self.hint.clear();
        let params = self.params.clone();
        let p = &*params;
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(GROUND_BOTTOM)).show(ctx, |ui| {
            let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH as f32, HEIGHT as f32));
            let painter = ui.painter().clone();
            gradient(&painter, full, 0.0, GROUND_TOP, GROUND_BOTTOM);
            // Light falling on the upper left.
            glow(&painter, pos2(170.0, -40.0), 620.0, alpha(ELECTRIC, 0.22));
            let grain = self.grain.get_or_insert_with(|| ctx.load_texture("grain", grain(), TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::NEAREST }));
            painter.image(grain.id(), full, Rect::from_min_max(pos2(0.0, 0.0), pos2(WIDTH as f32 / 192.0, HEIGHT as f32 / 192.0)), Color32::WHITE);

            let s = self.settings();
            self.header(ui, p, setter);
            self.law_tabs(ui, p, setter, &s);
            let shared = self.shared.clone();
            let zoom = p.ui.read().zoom.min(ZOOMS.len() - 1);
            if let Some(hint) = self.chart.show(ui, CHART, p, &shared, &s, zoom, setter) {
                self.hint = hint;
            }
            let rects = panel_rects();
            for rect in rects {
                panel(&painter, rect);
            }
            self.travel(ui, p, setter, &s, rects[0]);
            self.curve(ui, p, setter, &s, rects[1]);
            self.steps(ui, p, setter, &s, rects[2]);
            self.echo(ui, p, setter, &s, rects[3]);
            self.output(ui, p, setter, &s, rects[4]);

            let y = HEIGHT as f32 - 19.0;
            if self.hint.is_empty() {
                line(&painter, pos2(MARGIN + 2.0, y), "Drag a dial up or down; hold Shift for fine steps, double-click for its default.", body(12.0), ICE_DIM, RIGHT - MARGIN);
            } else {
                // Long explanations are set a little smaller rather than cut short.
                let size = if width_of(&painter, &self.hint, body(12.0)) > RIGHT - MARGIN { 11.0 } else { 12.0 };
                line(&painter, pos2(MARGIN + 2.0, y), &self.hint, body(size), ICE_SOFT, RIGHT - MARGIN);
            }
        });
        self.scenes_popup(ctx, p, setter);
        ctx.request_repaint();
    }

    fn header(&mut self, ui: &mut Ui, p: &AnankeParams, setter: &ParamSetter) {
        let painter = ui.painter().clone();
        // The mark: three arrivals, each later and lower than the last.
        let origin = pos2(MARGIN + 2.0, 20.0);
        for (i, a) in [1.0, 0.62, 0.34].into_iter().enumerate() {
            let points = (0..=20)
                .map(|k| {
                    let t = k as f32 / 20.0;
                    pos2(origin.x + i as f32 * 7.0 + 15.0 * (1.0 - (1.0 - t).powf(2.6)), origin.y + 25.0 * t)
                })
                .collect();
            painter.add(Shape::line(points, stroke(2.2, alpha(GOLD, a))));
        }
        let r = text(&painter, pos2(MARGIN + 44.0, 33.0), Align2::LEFT_CENTER, "ANANKE", display(30.0), ICE, 3.0);
        caps(&painter, pos2(r.max.x + 16.0, 35.0), Align2::LEFT_CENTER, "dispersion line", 9.5, ICE_DIM);
        painter.line_segment([pos2(MARGIN, 64.5), pos2(RIGHT, 64.5)], stroke(1.0, alpha(Color32::BLACK, 0.25)));
        painter.line_segment([pos2(MARGIN, 65.5), pos2(RIGHT, 65.5)], stroke(1.0, alpha(ICE, 0.12)));

        // Scenes.
        let current = p.ui.read().scene.clone();
        let index = SCENES.iter().position(|s| s.name == current);
        let edited = index.map(|i| !SCENES[i].matches(p)).unwrap_or(true);
        let centre = WIDTH as f32 * 0.5 + 10.0;
        let slot = Rect::from_center_size(pos2(centre, 33.0), vec2(262.0, 32.0));
        painter.rect_stroke(slot.translate(vec2(0.0, 1.0)), 16.0, stroke(1.0, alpha(ICE, 0.14)), StrokeKind::Outside);
        painter.rect_filled(slot, 16.0, alpha(rgb(4, 8, 56), 0.72));
        let name_rect = Rect::from_center_size(slot.center(), vec2(196.0, 30.0));
        let resp = hit(ui, "scene-name", name_rect);
        let hot = resp.hovered() || self.scenes_open;
        let r = text(&painter, pos2(centre, 33.0), Align2::CENTER_CENTER, &current, semibold(14.0), if hot { GOLD_HOT } else { ICE }, 0.3);
        if edited {
            painter.circle_filled(pos2(r.max.x + 8.0, 33.0), 2.5, GOLD);
        }
        if resp.clicked() {
            self.scenes_open = !self.scenes_open;
            self.popup_fresh = true;
        }
        let about = index.map(|i| SCENES[i].about).unwrap_or("");
        self.tip(&resp, &format!("{about} Click to choose a scene; scenes leave the mix, the output and the pitch as they are."));
        for (right, x) in [(false, slot.left() + 18.0), (true, slot.right() - 18.0)] {
            let resp = arrow(ui, ("scene", right), pos2(x, 33.0), right);
            if resp.clicked() {
                let n = SCENES.len();
                let i = index.map(|i| (i + if right { 1 } else { n - 1 }) % n).unwrap_or(0);
                SCENES[i].apply(p, setter);
                p.ui.write().scene = SCENES[i].name.to_string();
            }
            self.tip(&resp, if right { "Next scene" } else { "Previous scene" });
        }

        // Silence, at once. Ringed in gold while the limiter is holding the level down.
        let limiting = p.limiter.value() && self.shared.limiting() < 0.94;
        let resp = button(ui, "panic", Rect::from_min_size(pos2(centre + 142.0, 21.0), vec2(58.0, 24.0)), "panic", limiting);
        if resp.clicked() {
            self.shared.panic.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.tip(&resp, "Silences everything that is ringing or echoing, at once. The settings stay as they are. It lights up while the limiter is holding the level down.");

        // Path or resonator, and the on switch.
        let mode = Rect::from_min_size(pos2(RIGHT - 322.0, 20.0), vec2(204.0, 26.0));
        if let Some(i) = choose(ui, setter, &p.mode, mode, &["Path", "Resonator"], true) {
            self.hint = ["Path: the line is open. What goes in comes out once, each frequency in its own time, and again for every echo.", "Resonator: the line is short and closed into a loop. It rings at the notes played, with partials set by the curve."][i].to_string();
        }
        let on = !p.bypass.value();
        let resp = toggle(ui, "active", pos2(RIGHT - 90.0, 33.0), "active", on, true);
        if resp.clicked() {
            set(setter, &p.bypass, on);
        }
        self.tip(&resp, "Switches the line off without changing the timing: the dry signal stays less than a millisecond late, as the line is.");
    }

    /// The laws, as a row of names over the chart; the chosen one is underlined in gold.
    fn law_tabs(&mut self, ui: &mut Ui, p: &AnankeParams, setter: &ParamSetter, s: &Settings) {
        let painter = ui.painter().clone();
        caps(&painter, pos2(MARGIN + 2.0, TABS_Y), Align2::LEFT_CENTER, "law", 9.0, ICE_DIM);
        let names = LawParam::variants();
        let current = p.law.value().to_index();
        let mut x = MARGIN + 44.0;
        for (i, name) in names.iter().enumerate() {
            let w = caps_width(&painter, name, 11.0);
            let rect = Rect::from_min_size(pos2(x - 9.0, TABS_Y - 13.0), vec2(w + 18.0, 26.0));
            let resp = ui.interact(rect, Id::new(("law", i)), Sense::click());
            let on = i == current;
            caps(&painter, pos2(x, TABS_Y), Align2::LEFT_CENTER, name, 11.0, if on || resp.hovered() { ICE } else { ICE_SOFT });
            if on {
                painter.rect_filled(Rect::from_min_size(pos2(x, TABS_Y + 9.0), vec2(w, 2.0)), 1.0, GOLD);
                glow(&painter, pos2(x + w * 0.5, TABS_Y + 10.0), w * 0.7, alpha(GOLD, 0.14));
            } else if resp.hovered() {
                painter.rect_filled(Rect::from_min_size(pos2(x, TABS_Y + 9.0), vec2(w, 2.0)), 1.0, alpha(ICE, 0.35));
            }
            if resp.clicked() && !on {
                let law = LawParam::from_index(i);
                if law == LawParam::Drawn {
                    // Drawing starts from the curve that was there.
                    let profile = Profile::new(&Curve { reverse: false, wrap: false, steps: Steps::Off, ..s.curve }, None);
                    *p.drawn.write() = (0..POINTS).map(|k| profile.at((F_MIN * (OCTAVES * k as f32 / (POINTS - 1) as f32).exp2()) as f64) as f32).collect();
                }
                set(setter, &p.law, law);
            }
            self.tip(&resp, LAW_ABOUT[i]);
            x += w + 26.0;
        }
        // How much time the chart shows.
        let zoom = p.ui.read().zoom.min(ZOOMS.len() - 1);
        let span = ZOOMS[zoom].0;
        let shown = if span >= 1.0 { format!("{span:.0} s") } else { format!("{:.0} ms", span * 1000.0) };
        caption(&painter, pos2(RIGHT - 252.0, TABS_Y), "view", true);
        let (delta, resp) = stepper(ui, "zoom", Rect::from_min_size(pos2(RIGHT - 218.0, TABS_Y - 11.0), vec2(96.0, 22.0)), &shown, true);
        if delta != 0 {
            p.ui.write().zoom = (zoom as i32 + delta).clamp(0, ZOOMS.len() as i32 - 1) as usize;
        }
        self.tip(&resp, "How much time the width of the chart shows. It stays put while the distance is turned; use the arrows or the wheel to see more or less.");
        let resp = toggle(ui, "reverse", pos2(RIGHT - 100.0, TABS_Y), "reverse", p.reverse.value(), true);
        if resp.clicked() {
            set(setter, &p.reverse, !p.reverse.value());
        }
        self.tip(&resp, "Turns the curve round: what arrived first arrives last.");
    }

    fn travel(&mut self, ui: &mut Ui, p: &AnankeParams, setter: &ParamSetter, s: &Settings, rect: Rect) {
        let painter = ui.painter().clone();
        let (x, y) = (rect.left(), rect.top());
        let c = pos2(x + 74.0, y + 98.0);
        if s.mode == Mode::Path {
            let counted = s.curve.steps != Steps::Off && p.spacing.value() == SpacingParam::Even;
            heading(&painter, pos2(x + 14.0, y + 20.0), if counted { "step" } else { "distance" }, rect.right() - 14.0);
            let resp = if p.sync.value() { big_knob(ui, setter, &p.division, c) } else { big_knob(ui, setter, &p.distance, c) };
            self.tip(
                &resp,
                if counted {
                    "The time from one step to the next."
                } else if p.anchor_on.value() {
                    "How far the sound travels: the time at which the anchor frequency arrives."
                } else {
                    "How far the sound travels: the time from the first frequency to arrive to the last."
                },
            );
            let col = x + 138.0;
            let resp = toggle(ui, "sync", pos2(col, y + 62.0), "tempo", p.sync.value(), true);
            if resp.clicked() {
                set(setter, &p.sync, !p.sync.value());
            }
            self.tip(&resp, "Measures the distance in note values at the host's tempo instead of in milliseconds.");
            let resp = toggle(ui, "anchor", pos2(col, y + 90.0), "anchor", p.anchor_on.value(), !counted);
            if resp.clicked() {
                set(setter, &p.anchor_on, !p.anchor_on.value());
            }
            self.tip(&resp, "Measures the distance at one frequency of your choosing instead of at the last to arrive: that frequency lands exactly on the time set.");
            let resp = knob(ui, setter, &p.anchor, pos2(col + 34.0, y + 106.0), 76.0, "at", None, false, p.anchor_on.value() && !counted);
            self.tip(&resp, "The frequency the distance is measured at. It can be dragged on the chart as well.");
        } else {
            heading(&painter, pos2(x + 14.0, y + 20.0), "stiffness", rect.right() - 14.0);
            let resp = big_knob(ui, setter, &p.stiffness, c);
            self.tip(&resp, "How far the curve pulls the partials apart. At nothing the loop is a plain string with harmonic partials; towards the top a bar, then a bell.");
            let col = x + 138.0;
            caption(&painter, pos2(col, y + 52.0), "pitch", true);
            let (delta, resp) = stepper(ui, "pitch", Rect::from_min_size(pos2(col, y + 62.0), vec2(84.0, 24.0)), &note_name(p.pitch.value()), true);
            if delta != 0 {
                set(setter, &p.pitch, (p.pitch.value() + delta).clamp(24, 96));
            }
            self.tip(&resp, "The note the resonator rings at until a key is played. From then on it follows the last chord played, up to six notes.");
            let resp = toggle(ui, "gate", pos2(col, y + 112.0), "gate", p.gate.value(), true);
            if resp.clicked() {
                set(setter, &p.gate, !p.gate.value());
            }
            self.tip(&resp, "Lets the input into the resonator only while a key is held; what is ringing rings out.");
            // The notes in force.
            let names: Vec<String> = s.notes[..s.count].iter().map(|n| note_name(*n as i32)).collect();
            let lit = self.shared.keys_down.load(std::sync::atomic::Ordering::Relaxed);
            caption(&painter, pos2(col, y + 142.0), "ringing at", true);
            line(&painter, pos2(col, y + 159.0), &names.join(" "), mono(11.0), if lit { GOLD_HOT } else { ICE }, 88.0);
        }
    }

    fn curve(&mut self, ui: &mut Ui, p: &AnankeParams, setter: &ParamSetter, s: &Settings, rect: Rect) {
        let painter = ui.painter().clone();
        let (x, y) = (rect.left(), rect.top());
        heading(&painter, pos2(x + 14.0, y + 20.0), "curve", rect.right() - 14.0);
        let law = s.curve.law;
        let cell = (rect.width() - 16.0) / 3.0;
        let at = |i: usize| pos2(x + 8.0 + cell * (i as f32 + 0.5), y + 44.0);
        let shape = law.shape_name();
        let resp = knob(ui, setter, &p.shape, at(0), cell, shape.unwrap_or("shape"), None, false, shape.is_some());
        self.tip(
            &resp,
            match law {
                Law::Nose => "Where the nose is: the frequency that arrives first.",
                Law::Pipe => "The cutoff of the pipe: the frequency that arrives last, if at all.",
                Law::Spring => "The transition frequency of the spring, which the sweep slows towards.",
                Law::Even => "Bends the sweep: more of the time spent in the highs, or in the lows.",
                _ => "This law has no shape of its own to set.",
            },
        );
        let banded = law != Law::Drawn;
        let resp = knob(ui, setter, &p.lo, at(1), cell, "low", None, false, banded);
        self.tip(&resp, "The low edge of the band the law is spread over; below it everything arrives together. As a resonator, only the width of the band counts: it starts at the note.");
        let resp = knob(ui, setter, &p.hi, at(2), cell, "high", None, false, banded);
        self.tip(&resp, "The high edge of the band the law is spread over; above it everything arrives together.");

        let resp = toggle(ui, "wrap", pos2(x + 16.0, y + 148.0), "repeat every octave", p.wrap.value(), true);
        if resp.clicked() {
            set(setter, &p.wrap, !p.wrap.value());
        }
        self.tip(&resp, "Squeezes the whole curve into one octave, from the root up, and repeats it in every octave: all octaves sweep at once.");
        // As a resonator the repeating octave starts at the note played, whatever the root.
        let live = matches!(s.curve.steps, Steps::Scale | Steps::Octaves) || (s.mode == Mode::Path && p.wrap.value());
        caption(&painter, pos2(x + 18.0, y + 180.0), "root", live);
        let (delta, resp) = stepper(ui, "root", Rect::from_min_size(pos2(x + 60.0, y + 168.0), vec2(84.0, 24.0)), NOTE_NAMES[p.root.value().rem_euclid(12) as usize], live);
        if delta != 0 {
            set(setter, &p.root, (p.root.value() + delta).rem_euclid(12));
        }
        self.tip(&resp, "The root: where the repeating octave starts, and the note the scale and the octave steps are counted from.");
    }

    fn steps(&mut self, ui: &mut Ui, p: &AnankeParams, setter: &ParamSetter, s: &Settings, rect: Rect) {
        let painter = ui.painter().clone();
        let (x, y) = (rect.left(), rect.top());
        heading(&painter, pos2(x + 14.0, y + 20.0), "steps", rect.right() - 14.0);
        let w = rect.width() - 28.0;
        if let Some(i) = choose(ui, setter, &p.steps, Rect::from_min_size(pos2(x + 14.0, y + 42.0), vec2(w, 26.0)), &["Off", "Semi", "Scale", "Oct"], true) {
            self.hint = [
                "No steps: the curve is smooth.",
                "Cuts the curve into semitones: everything within a quarter tone of a note arrives with that note.",
                "Cuts the curve into the notes of the scale: what lies between two of them arrives with the nearer.",
                "Cuts the curve into octaves, counted from the root.",
            ][i]
                .to_string();
        }
        let stepped = p.steps.value() != StepsParam::Off;
        caption(&painter, pos2(x + 16.0, y + 84.0), "each step arrives", stepped);
        if let Some(i) = choose(ui, setter, &p.spacing, Rect::from_min_size(pos2(x + 14.0, y + 93.0), vec2(w, 26.0)), &["By curve", "In turn"], stepped) {
            self.hint = ["By curve: each step arrives when the curve says its note does.", "In turn: the steps arrive one after another at equal intervals, in the order the curve gives. The distance becomes the time from one step to the next."][i].to_string();
        }
        let scaled = p.steps.value() == StepsParam::Scale;
        caption(&painter, pos2(x + 16.0, y + 135.0), "scale", scaled);
        let index = (p.scale.value().max(0) as usize).min(SCALES.len() - 1);
        let (delta, resp) = stepper(ui, "scale", Rect::from_min_size(pos2(x + 14.0, y + 144.0), vec2(w, 24.0)), SCALES[index].0, scaled);
        if delta != 0 {
            set(setter, &p.scale, (index as i32 + delta).rem_euclid(SCALES.len() as i32));
        }
        self.tip(&resp, "The scale whose notes are the steps, counted from the root.");
        // The scale as twelve dots, the root first. Clicking one makes the scale a custom one.
        let mask = p.scale_mask();
        for i in 0..12 {
            let c = pos2(x + 22.0 + i as f32 * (w - 16.0) / 11.0, y + 187.0);
            let resp = ui.interact(Rect::from_center_size(c, vec2((w - 16.0) / 11.0, 22.0)), Id::new(("scale-note", i)), Sense::click());
            let on = mask & (1 << i) != 0;
            let hot = resp.hovered();
            if on {
                let colour = if !scaled { ICE_DIM } else if i == 0 { GOLD } else { ICE };
                painter.circle_filled(c, if hot { 5.0 } else { 4.0 }, if hot { mix(colour, Color32::WHITE, 0.4) } else { colour });
            } else {
                painter.circle_stroke(c, if hot { 4.5 } else { 3.5 }, stroke(1.0, alpha(ICE, if hot { 0.9 } else if scaled { 0.4 } else { 0.25 })));
            }
            if resp.clicked() {
                // Never the last note: a scale has at least one.
                let changed = mask ^ (1 << i);
                if changed != 0 {
                    set(setter, &p.custom, changed as i32);
                    set(setter, &p.scale, CUSTOM_SCALE as i32);
                }
            }
            let name = NOTE_NAMES[(p.root.value().rem_euclid(12) as usize + i) % 12];
            self.tip(&resp, &format!("{name}: click to {} it. This makes the scale a custom one.", if on { "take out" } else { "put in" }));
        }
        let _ = s;
    }

    fn echo(&mut self, ui: &mut Ui, p: &AnankeParams, setter: &ParamSetter, s: &Settings, rect: Rect) {
        let painter = ui.painter().clone();
        let (x, y) = (rect.left(), rect.top());
        let path = s.mode == Mode::Path;
        heading(&painter, pos2(x + 14.0, y + 20.0), if path { "echo" } else { "ring" }, rect.right() - 14.0);
        let cell = (rect.width() - 16.0) / 3.0;
        let at = |i: usize| pos2(x + 8.0 + cell * (i as f32 + 0.5), y + 44.0);
        if path {
            let resp = knob(ui, setter, &p.feedback, at(0), cell, "feedback", None, true, true);
            self.tip(&resp, "How much of what comes out goes round again. Every pass is spread once more, so the echoes of a click are ever longer sweeps. Below zero the sign is turned round.");
            let live = s.feedback.abs() > 0.005;
            let resp = if p.echo_sync.value() { knob(ui, setter, &p.echo_division, at(1), cell, "time", None, false, live) } else { knob(ui, setter, &p.echo, at(1), cell, "time", None, false, live) };
            self.tip(&resp, "The plain delay before the output goes round again. Short times turn the echo into a comb, and that towards a resonator.");
            let resp = knob(ui, setter, &p.damping, at(2), cell, "damping", None, false, live);
            self.tip(&resp, "A lowpass in the way round: each echo is duller than the last.");
            let resp = toggle(ui, "echo-sync", pos2(x + 16.0, y + 148.0), "time by tempo", p.echo_sync.value(), live);
            if resp.clicked() {
                set(setter, &p.echo_sync, !p.echo_sync.value());
            }
            self.tip(&resp, "Measures the echo time in note values at the host's tempo.");
        } else {
            let decay = s.decay();
            let shown = format!("{}{}", if s.feedback < 0.0 { "−" } else { "" }, if decay >= 1.0 { format!("{decay:.1} s") } else { format!("{:.0} ms", decay * 1000.0) });
            let resp = knob(ui, setter, &p.feedback, at(0), cell, "decay", Some(&shown), true, true);
            self.tip(&resp, "How long the notes ring. Below zero the loop is closed with the sign turned round, which leaves only the odd partials, as in a pipe closed at one end.");
            let resp = knob(ui, setter, &p.echo, at(1), cell, "time", None, false, false);
            self.tip(&resp, "The echo time has no part in the resonator: the loop is as long as the note asks.");
            let resp = knob(ui, setter, &p.damping, at(2), cell, "damping", None, false, true);
            self.tip(&resp, "A lowpass in the loop: the high partials die away sooner.");
        }
    }

    fn output(&mut self, ui: &mut Ui, p: &AnankeParams, setter: &ParamSetter, s: &Settings, rect: Rect) {
        let painter = ui.painter().clone();
        let (x, y) = (rect.left(), rect.top());
        heading(&painter, pos2(x + 14.0, y + 20.0), "output", rect.right() - 14.0);
        let cell = (rect.width() - 16.0) / 3.0;
        let at = |i: usize| pos2(x + 8.0 + cell * (i as f32 + 0.5), y + 44.0);
        let near = if s.stereo.abs() < 0.005 { "even".to_string() } else { format!("{} {:.0}", if s.stereo > 0.0 { "L" } else { "R" }, s.stereo.abs() * 100.0) };
        let resp = knob(ui, setter, &p.stereo, at(0), cell, "nearer", Some(&near), true, true);
        self.tip(&resp, "Moves one ear towards the source: to the right the left ear is nearer and hears less of the spread, so sweeps travel across from left to right. As a resonator, the ears get different stiffness.");
        let resp = knob(ui, setter, &p.mix, at(1), cell, "mix", None, false, true);
        self.tip(&resp, "The line against the dry signal.");
        let resp = knob(ui, setter, &p.gain, at(2), cell, "level", None, false, true);
        self.tip(&resp, "The output level.");
        let resp = toggle(ui, "limiter", pos2(x + 16.0, y + 186.0), "limiter", p.limiter.value(), true);
        if resp.clicked() {
            set(setter, &p.limiter, !p.limiter.value());
        }
        self.tip(&resp, "Holds the line's output under full scale wherever feedback can build it up: with an echo, and as a resonator, where a tone right on a long-ringing note grows very loud. It comes down at once and lets go slowly.");
        if p.limiter.value() && self.shared.limiting() < 0.94 {
            let db = 20.0 * self.shared.limiting().max(1e-4).log10();
            text(&painter, pos2(rect.right() - 16.0, y + 186.0), Align2::RIGHT_CENTER, &format!("{db:.0} dB"), mono(10.0), GOLD_HOT, 0.0);
        }
        // Which ear is where.
        let c = pos2(rect.center().x, y + 148.0);
        let half = rect.width() * 0.5 - 30.0;
        painter.line_segment([pos2(c.x - half, c.y), pos2(c.x + half, c.y)], stroke(1.0, alpha(ICE, 0.18)));
        painter.circle_filled(pos2(c.x - half, c.y), 2.5, GOLD);
        caps(&painter, pos2(c.x - half, c.y + 14.0), Align2::CENTER_CENTER, "source", 8.0, ICE_DIM);
        let far = s.nearness();
        for (ear, name, dy) in [(far[0], "L", -11.0), (far[1], "R", 11.0)] {
            let ex = c.x - half + (0.25 + 0.75 * ear) * 2.0 * half;
            painter.circle_filled(pos2(ex, c.y), 4.0, ICE);
            text(&painter, pos2(ex, c.y + dy), Align2::CENTER_CENTER, name, semibold(9.5), ICE_SOFT, 0.0);
        }
    }

    fn scenes_popup(&mut self, ctx: &egui::Context, p: &AnankeParams, setter: &ParamSetter) {
        if !self.scenes_open {
            return;
        }
        let rows = SCENES.len().div_ceil(2);
        let (cell_w, cell_h) = (372.0, 54.0);
        let size = vec2(2.0 * cell_w + 16.0, rows as f32 * cell_h + 16.0);
        let pos = pos2(WIDTH as f32 * 0.5 + 10.0 - size.x * 0.5, 56.0);
        let mut close = false;
        let area = egui::Area::new(Id::new("scenes")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::click());
            let painter = ui.painter().clone();
            shadow(&painter, rect, 14.0, 28, 10, 120);
            gradient(&painter, rect, 14.0, rgb(14, 24, 120), rgb(8, 14, 86));
            painter.rect_stroke(rect, 14.0, stroke(1.0, alpha(ICE, 0.22)), StrokeKind::Inside);
            for (i, scene) in SCENES.iter().enumerate() {
                let cell = Rect::from_min_size(pos2(rect.min.x + 8.0 + (i / rows) as f32 * cell_w, rect.min.y + 8.0 + (i % rows) as f32 * cell_h), vec2(cell_w, cell_h));
                let resp = ui.interact(cell, Id::new(("scene", i)), Sense::click());
                let on = p.ui.read().scene == scene.name;
                if resp.hovered() {
                    painter.rect_filled(cell.shrink(1.0), 9.0, alpha(ICE, 0.1));
                }
                if on {
                    painter.rect_filled(Rect::from_min_size(pos2(cell.min.x + 6.0, cell.min.y + 9.0), vec2(2.0, 12.0)), 1.0, GOLD);
                }
                text(&painter, pos2(cell.min.x + 16.0, cell.min.y + 14.0), Align2::LEFT_CENTER, scene.name, semibold(13.0), if on { GOLD_HOT } else { ICE }, 0.2);
                caps(&painter, pos2(cell.max.x - 12.0, cell.min.y + 14.0), Align2::RIGHT_CENTER, if scene.mode == ModeParam::Path { "path" } else { "resonator" }, 8.0, ICE_DIM);
                paragraph(&painter, pos2(cell.min.x + 16.0, cell.min.y + 23.0), scene.about, body(10.5), ICE_SOFT, cell_w - 30.0);
                if resp.clicked() {
                    scene.apply(p, setter);
                    p.ui.write().scene = scene.name.to_string();
                    close = true;
                }
            }
        });
        // A click anywhere else closes the popup.
        let outside = ctx.input(|i| i.pointer.any_click() && i.pointer.interact_pos().map(|pos| !area.response.rect.contains(pos)).unwrap_or(false));
        if close || (outside && !self.popup_fresh) || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.scenes_open = false;
        }
        self.popup_fresh = false;
    }
}
