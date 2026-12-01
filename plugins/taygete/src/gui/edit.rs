//! The Sound page (a channel strip per pad, plus kit, master and send effects) and the Beat
//! page (step sequencer, accentuator, groove).

use std::sync::atomic::Ordering;

use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Shape, StrokeKind};

use super::slots::note_name;
use super::widgets::*;
use super::{Gui, SeqMode, MARGIN, STRIP_W};
use crate::library;
use crate::model::*;
use crate::presets;

/// Height of a sequencer lane.
const LANE_H: f32 = 50.0;
/// Where the step grid starts, from the left edge of the page.
const GRID_X: f32 = 186.0;
/// Width of the step grid. A bar always fills it, so cells get narrower as bars get longer.
const GRID_W: f32 = 1040.0;
const LCD: Color32 = Color32::from_rgb(20, 16, 11);

macro_rules! kn {
    ($self:ident, $ui:ident, $rect:expr, $id:expr, $field:expr, $min:expr, $max:expr, $def:expr, $col:expr, $label:expr, $tip:expr) => {{
        let mut v = $field;
        let r = knob($ui, $rect, $id, &mut v, $min, $max, $def, $col, $label);
        if r.changed() {
            $field = v;
            $self.touch();
        }
        help($ui, &r, &$tip);
    }};
}

/// Whether a step carries what the current edit mode edits (a note, a roll, a chance).
fn step_is_set(st: &Step, mode: SeqMode) -> bool {
    match mode {
        SeqMode::Notes => st.is_on(),
        SeqMode::Rolls => st.is_on() && st.roll > 1,
        SeqMode::Chance => st.is_on() && st.chance < 100,
    }
}

/// `create` allows turning on a step that has no note yet (chance painting never does).
fn step_on(st: &mut Step, mode: SeqMode, create: bool) {
    match mode {
        SeqMode::Notes => {
            if !st.is_on() {
                *st = Step::on(100);
            }
        }
        SeqMode::Rolls => {
            if !st.is_on() {
                st.vel = 100;
            }
            st.roll = st.roll.max(2);
        }
        SeqMode::Chance => {
            if !st.is_on() && create {
                st.vel = 100;
            }
            if st.is_on() {
                st.chance = st.chance.min(50);
            }
        }
    }
}

fn step_off(st: &mut Step, mode: SeqMode) {
    match mode {
        SeqMode::Notes => *st = Step::default(),
        SeqMode::Rolls => st.roll = 1,
        SeqMode::Chance => st.chance = 100,
    }
}

fn cycle<T: Copy + PartialEq>(all: &[T], cur: T, back: bool) -> T {
    let i = all.iter().position(|x| *x == cur).unwrap_or(0);
    let n = all.len();
    all[if back { (i + n - 1) % n } else { (i + 1) % n }]
}

/// A printed section name with a rule running to the right edge.
fn section(ui: &egui::Ui, x: f32, y: f32, w: f32, s: &str) {
    let p = ui.painter();
    let r = p.text(pos2(x, y), Align2::LEFT_CENTER, s, font(8.5), INK_DIM);
    p.line_segment([pos2(r.right() + 6.0, y), pos2(x + w, y)], stroke(1.0, alpha(INK_DIM, 0.35)));
}

/// A groove between two modules of the faceplate.
fn divider(ui: &egui::Ui, x: f32, top: f32, bottom: f32) {
    let p = ui.painter();
    p.line_segment([pos2(x - 1.0, top), pos2(x - 1.0, bottom)], stroke(1.0, PLATE_LO));
    p.line_segment([pos2(x, top), pos2(x, bottom)], stroke(1.0, PLATE_HI));
}

impl Gui {
    // --- Sound page -----------------------------------------------------------------------

    pub(crate) fn sound_view(&mut self, ui: &mut egui::Ui, rect: Rect) {
        for slot in 0..NUM_SLOTS {
            let x0 = rect.left() + MARGIN + slot as f32 * STRIP_W;
            if slot > 0 {
                divider(ui, x0, rect.top() + 10.0, rect.bottom() - 10.0);
            }
            self.sound_strip(ui, Rect::from_min_max(pos2(x0, rect.top()), pos2(x0 + STRIP_W, rect.bottom())), slot);
        }
        let kx = rect.left() + MARGIN + NUM_SLOTS as f32 * STRIP_W;
        divider(ui, kx, rect.top() + 10.0, rect.bottom() - 10.0);
        self.kit_master_column(ui, Rect::from_min_max(pos2(kx, rect.top()), pos2(rect.right() - MARGIN, rect.bottom())));
    }

    /// One pad's channel strip. It sits right above that pad in the deck.
    fn sound_strip(&mut self, ui: &mut egui::Ui, strip: Rect, slot: usize) {
        let col = self.slot_color(slot);
        let x = strip.left() + 10.0;
        let y = strip.top();
        let w = STRIP_W - 20.0;
        let k = |i: usize, ky: f32| Rect::from_min_size(pos2(x + i as f32 * 50.0 + 3.0, y + ky), vec2(44.0, 60.0));
        let key = |i: usize, ky: f32| Rect::from_min_size(pos2(x + i as f32 * 51.0, y + ky), vec2(48.0, 22.0));

        // Header.
        {
            let flash = self.slot_flash(slot);
            let has = self.p.slots[slot].sample.is_some();
            let p = ui.painter();
            led(p, pos2(x + 6.0, y + 17.0), 3.0, col, if has { 0.3 + 0.7 * flash } else { 0.0 });
            let label = self.p.slots[slot].sample.as_ref().map(|s| s.category.short()).unwrap_or("EMPTY");
            p.text(pos2(x + 17.0, y + 17.0), Align2::LEFT_CENTER, format!("{}  {}", slot + 1, label), font(10.5), INK);
            p.text(pos2(x + w, y + 17.0), Align2::RIGHT_CENTER, note_name(slot), mono(9.0), INK_DIM);
        }

        // Waveform: opens the sample editor.
        let wr = Rect::from_min_size(pos2(x, y + 30.0), vec2(w, 70.0));
        let resp = ui.interact(wr, ui.id().with(("wave", slot)), Sense::click());
        well(ui.painter(), wr, 4.0, if resp.hovered() { Color32::from_rgb(32, 27, 20) } else { LCD });
        let (s, e) = (self.p.slots[slot].start, self.p.slots[slot].end);
        let peaks = self.overview(slot).to_vec();
        if !peaks.is_empty() {
            let n = peaks.len();
            let a = ((s.min(e) * n as f32) as usize).min(n - 1);
            let b = ((s.max(e) * n as f32).ceil() as usize).clamp(a + 1, n);
            waveform(&ui.painter_at(wr), wr.shrink(5.0), &peaks[a..b], col);
        }
        if resp.clicked() {
            self.sample_editor = if self.sample_editor == Some(slot) { None } else { Some(slot) };
        }
        help(ui, &resp, "Sample display: click to edit start/end, fades, stereo mode and phase.");

        section(ui, x, y + 118.0, w, "ENVELOPE");
        kn!(self, ui, k(0, 127.0), ("trn", slot), self.p.slots[slot].transient, -1.0, 1.0, 0.0, col, "TRANS",
            format!("Transient: {:+.0}% — boost or soften the attack.", self.p.slots[slot].transient * 100.0));
        kn!(self, ui, k(1, 127.0), ("hld", slot), self.p.slots[slot].hold, 0.0, 1.0, 0.0, col, "HOLD",
            format!("Hold: {:.0} ms at full level before the decay starts.", hold_seconds(self.p.slots[slot].hold) * 1000.0));
        kn!(self, ui, k(2, 127.0), ("dec", slot), self.p.slots[slot].decay, 0.0, 1.0, 1.0, col, "DECAY",
            match decay_seconds(self.p.slots[slot].decay) {
                Some(d) => format!("Decay: {:.0} ms", d * 1000.0),
                None => "Decay: off (the whole sample plays).".to_string(),
            });

        section(ui, x, y + 204.0, w, "PITCH & TONE");
        kn!(self, ui, k(0, 213.0), ("pit", slot), self.p.slots[slot].pitch, -12.0, 12.0, 0.0, col, "PITCH",
            format!("Pitch: {:+.1} semitones", self.p.slots[slot].pitch));
        kn!(self, ui, k(1, 213.0), ("ton", slot), self.p.slots[slot].tone, -1.0, 1.0, 0.0, col, "TONE",
            format!("Tone: {:+.0}% — tilt the balance towards lows or highs.", self.p.slots[slot].tone * 100.0));
        {
            let r = Rect::from_min_size(pos2(x + 107.0, y + 224.0), vec2(36.0, 22.0));
            let v = self.p.slots[slot].pitch_spread;
            let resp = letter_toggle(ui, r, ("spread", slot), ["OFF", "<>", "«»"][v as usize % 3], v > 0, col);
            if resp.clicked() {
                self.p.slots[slot].pitch_spread = (v + 1) % 3;
                self.touch();
            }
            ui.painter().text(pos2(r.center().x, y + 265.0), Align2::CENTER_CENTER, "SPREAD", font(8.8), INK_DIM);
            help(ui, &resp, "Pitch spread: detune left against right for width (off / subtle / wide).");
        }

        // Cut: two-ended filter.
        section(ui, x, y + 290.0, w, "CUT");
        {
            let r = Rect::from_min_size(pos2(x, y + 300.0), vec2(w, 20.0));
            let (mut lo, mut hi) = (self.p.slots[slot].cut_lo, self.p.slots[slot].cut_hi);
            let resp = range_slider(ui, r, ("cut", slot), &mut lo, &mut hi, col);
            if resp.changed() {
                self.p.slots[slot].cut_lo = lo;
                self.p.slots[slot].cut_hi = hi;
                self.touch();
            }
            help(ui, &resp, &format!("Cut: keep {:.0} Hz – {:.0} Hz. Drag either end; double-click to reset.", cut_to_hz(lo), cut_to_hz(hi)));
        }

        section(ui, x, y + 340.0, w, "VELOCITY · VARIATION");
        kn!(self, ui, k(0, 349.0), ("vel", slot), self.p.slots[slot].vel_volume, 0.0, 1.0, 0.8, col, "LEVEL",
            format!("Velocity → volume: {:.0}%", self.p.slots[slot].vel_volume * 100.0));
        kn!(self, ui, k(1, 349.0), ("vst", slot), self.p.slots[slot].vel_start, 0.0, 1.0, 0.0, col, "START",
            format!("Velocity → sample start: {:.0}% (soft hits skip part of the attack).", self.p.slots[slot].vel_start * 100.0));
        {
            let mut v = self.p.slots[slot].wander;
            let r = knob(ui, k(2, 349.0), ("wnd", slot), &mut v, 0.0, 1.0, 0.0, col, "WANDER");
            if r.changed() {
                let was_off = self.p.slots[slot].wander <= 0.0;
                self.p.slots[slot].wander = v;
                if v > 0.0 && (was_off || self.p.slots[slot].wander_pool.is_empty()) {
                    if let Some(i) = self.slot_lib_index(slot) {
                        self.p.slots[slot].wander_pool = self.wander_pool_for(i as usize);
                    }
                }
                self.touch();
            }
            help(ui, &r, &format!("Wander: {:.0}% of hits play one of the 8 most similar samples instead — instant round-robin variation.", v * 100.0));
        }

        section(ui, x, y + 426.0, w, "MIX");
        kn!(self, ui, k(0, 435.0), ("pan", slot), self.p.slots[slot].pan, -1.0, 1.0, 0.0, col, "PAN",
            format!("Pan: {:+.0}%", self.p.slots[slot].pan * 100.0));
        for i in 0..2 {
            kn!(self, ui, k(i + 1, 435.0), ("send", slot, i), self.p.slots[slot].send[i], 0.0, 1.0, 0.0, col, ["FX 1", "FX 2"][i],
                format!("Send to FX {}: {:.0}%", i + 1, self.p.slots[slot].send[i] * 100.0));
        }

        // Playback keys.
        section(ui, x, y + 512.0, w, "PLAYBACK");
        {
            let poly = self.p.slots[slot].poly;
            let resp = letter_toggle(ui, key(0, 523.0), ("poly", slot), if poly { "POLY" } else { "MONO" }, !poly, col);
            if resp.clicked() {
                self.p.slots[slot].poly = !poly;
                self.touch();
            }
            help(ui, &resp, "Polyphonic: hits overlap. Monophonic: each hit cuts the previous one.");
            let resp = letter_toggle(ui, key(1, 523.0), ("rev", slot), "REV", self.p.slots[slot].reverse, col);
            if resp.clicked() {
                self.p.slots[slot].reverse ^= true;
                self.touch();
            }
            help(ui, &resp, "Reverse playback.");
            let g = self.p.slots[slot].mute_group;
            let label = if g == 0 { "GRP –".to_string() } else { format!("GRP {g}") };
            let resp = letter_toggle(ui, key(2, 523.0), ("grp", slot), &label, g > 0, col);
            if resp.clicked() {
                self.p.slots[slot].mute_group = (g + 1) % 5;
                self.touch();
            }
            help(ui, &resp, "Mute group: pads in the same group cut each other off (e.g. open and closed hats).");
        }
        ui.painter().text(pos2(x + 2.0, y + 563.0), Align2::LEFT_CENTER, "HAAS", font(8.8), INK_DIM);
        for (i, (letter, tip)) in [("L", "Haas: delay the left side slightly for extra width."), ("R", "Haas: delay the right side slightly for extra width.")].iter().enumerate() {
            let on = self.p.slots[slot].haas == i as u8 + 1;
            let resp = letter_toggle(ui, key(i + 1, 552.0), ("haas", slot, i), letter, on, col);
            if resp.clicked() {
                self.p.slots[slot].haas = if on { 0 } else { i as u8 + 1 };
                self.touch();
            }
            help(ui, &resp, tip);
        }
    }

    /// Kit, master and the two send effects, in the column above the kit block.
    fn kit_master_column(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let x = rect.left() + 12.0;
        let y = rect.top();
        let w = rect.width() - 12.0;
        let k = |i: usize, ky: f32| Rect::from_min_size(pos2(x + i as f32 * 54.0 + 2.0, y + ky), vec2(44.0, 60.0));

        section(ui, x, y + 17.0, w, "KIT");
        kn!(self, ui, k(0, 28.0), "kit-lev", self.p.kit_level, 0.0, 1.5, 1.0, ACCENT, "LEVEL",
            format!("Kit level: {:.0}%", self.p.kit_level * 100.0));
        kn!(self, ui, k(1, 28.0), "kit-pit", self.p.kit_pitch, -12.0, 12.0, 0.0, ACCENT, "PITCH",
            format!("Kit pitch: {:+.1} semitones for every pad.", self.p.kit_pitch));
        for i in 0..2 {
            let r = Rect::from_min_size(pos2(x + 36.0, y + 96.0 + i as f32 * 22.0), vec2(w - 36.0, 18.0));
            let mut v = self.p.kit_send[i];
            let resp = hslider(ui, r, ("kit-send", i), &mut v, 0.0, 1.0, 1.0, ACCENT);
            if resp.changed() {
                self.p.kit_send[i] = v;
                self.touch();
            }
            ui.painter().text(pos2(x, r.center().y), Align2::LEFT_CENTER, format!("FX {}", i + 1), font(8.8), INK_DIM);
            help(ui, &resp, &format!("Scales all sends into FX {}: {:.0}%", i + 1, v * 100.0));
        }

        section(ui, x, y + 158.0, w, "MASTER");
        let b = Rect::from_min_size(pos2(x, y + 172.0), vec2(92.0, 24.0));
        let resp = button(ui, b, "crunch-on", "CRUNCH", self.p.master.crunch_on, WARN);
        if resp.clicked() {
            self.p.master.crunch_on ^= true;
            self.touch();
        }
        help(ui, &resp, "Crunch: colour the whole kit with saturation or lo-fi grit.");
        let b = Rect::from_min_size(pos2(x, y + 202.0), vec2(92.0, 20.0));
        let resp = ui.interact(b, ui.id().with("crunch-kind"), Sense::click());
        well(ui.painter(), b, 3.0, LCD);
        ui.painter().text(b.center(), Align2::CENTER_CENTER, self.p.master.crunch_kind.label(), mono(8.8), if resp.hovered() { Color32::WHITE } else { AMBER });
        if resp.clicked() || resp.secondary_clicked() {
            self.p.master.crunch_kind = cycle(&CrunchKind::ALL, self.p.master.crunch_kind, resp.secondary_clicked());
            self.touch();
        }
        help(ui, &resp, "Crunch flavour. Click for the next one, right-click for the previous.");
        kn!(self, ui, Rect::from_min_size(pos2(x + 108.0, y + 168.0), vec2(44.0, 60.0)), "crunch-amt", self.p.master.crunch, 0.0, 1.0, 0.3, WARN, "AMOUNT",
            format!("Crunch amount: {:.0}%", self.p.master.crunch * 100.0));
        let b = Rect::from_min_size(pos2(x, y + 238.0), vec2(46.0, 22.0));
        let resp = button(ui, b, "mcut-on", "CUT", self.p.master.cut_on, ACCENT);
        if resp.clicked() {
            self.p.master.cut_on ^= true;
            self.touch();
        }
        help(ui, &resp, "Master cut filter on/off.");
        let r = Rect::from_min_size(pos2(x + 54.0, y + 239.0), vec2(w - 54.0, 20.0));
        let (mut lo, mut hi) = (self.p.master.cut_lo, self.p.master.cut_hi);
        let resp = range_slider(ui, r, "mcut", &mut lo, &mut hi, ACCENT);
        if resp.changed() {
            self.p.master.cut_lo = lo;
            self.p.master.cut_hi = hi;
            self.p.master.cut_on = true;
            self.touch();
        }
        help(ui, &resp, &format!("Master cut: keep {:.0} Hz – {:.0} Hz.", cut_to_hz(lo), cut_to_hz(hi)));
        let b = Rect::from_min_size(pos2(x, y + 268.0), vec2(w, 22.0));
        let resp = button(ui, b, "softclip", "SOFT CLIP", self.p.master.soft_clip, GOOD);
        if resp.clicked() {
            self.p.master.soft_clip ^= true;
            self.touch();
        }
        help(ui, &resp, "Soft clip: gently round off peaks at the output instead of clipping hard.");

        // Send effects.
        for i in 0..2 {
            let fy = y + 318.0 + i as f32 * 166.0;
            section(ui, x, fy, w, &format!("SEND EFFECT {}", i + 1));
            let b = Rect::from_min_size(pos2(x, fy + 14.0), vec2(40.0, 22.0));
            let resp = button(ui, b, ("fx-on", i), "ON", self.p.fx[i].on, ACCENT);
            if resp.clicked() {
                self.p.fx[i].on ^= true;
                self.touch();
            }
            help(ui, &resp, "Turn this send effect on or off.");
            let r = Rect::from_min_max(pos2(x + 46.0, fy + 14.0), pos2(x + w, fy + 36.0));
            let prev = icon_button(ui, Rect::from_min_size(r.min, vec2(16.0, 22.0)), ("fx-prev", i), Icon::Left, false, ACCENT);
            let next = icon_button(ui, Rect::from_min_size(pos2(r.right() - 16.0, r.top()), vec2(16.0, 22.0)), ("fx-next", i), Icon::Right, false, ACCENT);
            let name = Rect::from_min_max(pos2(r.left() + 18.0, r.top() + 1.0), pos2(r.right() - 18.0, r.bottom() - 1.0));
            well(ui.painter(), name, 3.0, LCD);
            ui.painter().with_clip_rect(name).text(name.center(), Align2::CENTER_CENTER, self.p.fx[i].kind.label(), mono(8.3), AMBER);
            if prev.clicked() || next.clicked() {
                self.p.fx[i].kind = cycle(&FxKind::ALL, self.p.fx[i].kind, prev.clicked());
                self.touch();
            }
            help(ui, &prev, "Previous effect type.");
            help(ui, &next, "Next effect type (four reverbs and four tempo-synced echoes).");
            kn!(self, ui, k(0, fy - y + 48.0), ("fx-len", i), self.p.fx[i].length, 0.0, 1.0, 0.4, ACCENT, "LENGTH",
                format!("Length: {:.0}% — reverb time or echo feedback.", self.p.fx[i].length * 100.0));
            kn!(self, ui, k(1, fy - y + 48.0), ("fx-ton", i), self.p.fx[i].tone, 0.0, 1.0, 0.5, ACCENT, "TONE",
                format!("Tone: {:.0}% — darker to brighter.", self.p.fx[i].tone * 100.0));
            kn!(self, ui, k(2, fy - y + 48.0), ("fx-lev", i), self.p.fx[i].level, 0.0, 1.0, 0.7, ACCENT, "LEVEL",
                format!("Effect return level: {:.0}%", self.p.fx[i].level * 100.0));
        }
    }

    // --- Beat page ------------------------------------------------------------------------

    pub(crate) fn beat_view(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let top = rect.top() + 10.0;
        for slot in 0..NUM_SLOTS {
            let y = top + slot as f32 * LANE_H;
            self.seq_row(ui, Rect::from_min_max(pos2(rect.left() + MARGIN, y), pos2(rect.right() - MARGIN, y + LANE_H)), slot);
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.paint = None;
        }
        self.beat_panel(ui, Rect::from_min_max(pos2(rect.left(), top + NUM_SLOTS as f32 * LANE_H), rect.max));
    }

    fn seq_row(&mut self, ui: &mut egui::Ui, row: Rect, slot: usize) {
        let col = self.slot_color(slot);
        let pat = self.p.beat.show.min(NUM_PATTERNS - 1);
        let cy = row.center().y;

        // Lane label.
        {
            let flash = self.slot_flash(slot);
            let has = self.p.slots[slot].sample.is_some();
            let p = ui.painter();
            led(p, pos2(row.left() + 8.0, cy - 7.0), 3.0, col, if has { 0.3 + 0.7 * flash } else { 0.0 });
            let label = self.p.slots[slot].sample.as_ref().map(|s| s.category.short()).unwrap_or("EMPTY");
            p.text(pos2(row.left() + 19.0, cy - 7.0), Align2::LEFT_CENTER, format!("{}  {}", slot + 1, label), font(10.5), INK);
        }
        let name = self.p.slots[slot].sample.as_ref().map(|s| s.name.clone()).unwrap_or_default();
        text_clipped(ui, Rect::from_min_max(pos2(row.left() + 19.0, cy + 2.0), pos2(row.left() + 136.0, cy + 18.0)), &name, 8.5, INK_DIM);

        // Accent enable.
        let r = Rect::from_min_size(pos2(row.left() + 142.0, cy - 11.0), vec2(24.0, 22.0));
        let on = self.p.beat.lanes[slot].accent;
        let resp = letter_toggle(ui, r, ("acc", slot), "A", on, col);
        if resp.clicked() {
            self.p.beat.lanes[slot].accent = !on;
            self.touch();
        }
        help(ui, &resp, "Accents: let the Accentuator shape this lane's velocities. Right-click for lane tools.");
        let mut lane_action: Option<usize> = None;
        resp.context_menu(|ui| {
            let items = ["Shift left", "Shift right", "Clear lane", "Random fill", "Even spacing (Euclid)", "Copy to the other pattern"];
            for (i, label) in items.iter().enumerate() {
                if ui.button(*label).clicked() {
                    lane_action = Some(i);
                    ui.close_menu();
                }
            }
        });
        let len = self.p.beat.steps();
        let cell_w = GRID_W / len as f32;
        if let Some(action) = lane_action {
            let group = self.p.beat.sig.group();
            let row = &mut self.p.beat.lanes[slot].steps;
            match action {
                0 => row[pat][..len].rotate_left(1 % len),
                1 => row[pat][..len].rotate_right(1 % len),
                2 => row[pat] = [Step::default(); MAX_STEPS],
                3 => {
                    for (i, st) in row[pat][..len].iter_mut().enumerate() {
                        let chance = if i % group == 0 { 0.55 } else if i % 2 == 0 { 0.35 } else { 0.18 };
                        *st = if self.rng.f32() < chance { Step::on(70 + self.rng.u8(0..50)) } else { Step::default() };
                    }
                }
                4 => {
                    let n = row[pat][..len].iter().filter(|s| s.is_on()).count();
                    let first = row[pat][..len].iter().position(|s| s.is_on()).unwrap_or(0);
                    let hits = if n == 0 { (len / group).max(1) } else { n };
                    row[pat][..len].copy_from_slice(&presets::euclid(hits, first, 100, len)[..len]);
                }
                _ => row[1 - pat] = row[pat],
            }
            self.touch();
        }


        // Steps.
        let gx = row.left() - MARGIN + GRID_X;
        let cells = Rect::from_min_size(pos2(gx, row.top() + 5.0), vec2(GRID_W, LANE_H - 10.0));
        let resp = ui.interact(cells, ui.id().with(("lane", slot)), Sense::click_and_drag());
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        let cell_at = |p: Pos2| (((p.x - gx) / cell_w).floor() as i32).clamp(0, len as i32 - 1) as usize;
        let (pressed, secondary) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.secondary_down()));
        let mode = self.seq_mode;
        let released = ui.input(|i| i.pointer.primary_released());
        if released {
            // A press on an existing note only removes it if the pointer never went anywhere:
            // otherwise the gesture was a value drag or a paint stroke.
            if let Some(pt) = &self.paint {
                if pt.lane == slot && pt.deferred_off && !pt.moved {
                    let cell = pt.cell;
                    step_off(&mut self.p.beat.lanes[slot].steps[pat][cell], mode);
                    self.touch();
                }
            }
        }
        if let Some(pp) = pointer {
            let ci = cell_at(pp);
            if resp.hovered() && secondary {
                if self.p.beat.lanes[slot].steps[pat][ci].is_on() {
                    self.p.beat.lanes[slot].steps[pat][ci] = Step::default();
                    self.touch();
                }
            } else if pressed && resp.hovered() {
                let st = &mut self.p.beat.lanes[slot].steps[pat][ci];
                let was_set = step_is_set(st, mode);
                if !was_set {
                    step_on(st, mode, true);
                    self.touch();
                }
                self.paint = Some(super::Paint { lane: slot, cell: ci, turn_on: !was_set, deferred_off: was_set, moved: false, travel: 0.0, acc: 0.0 });
            } else if resp.dragged() {
                let d = resp.drag_delta();
                let mut changed = false;
                if let Some(pt) = self.paint.as_mut().filter(|pt| pt.lane == slot) {
                    pt.travel += d.x.abs() + d.y.abs();
                    let row = &mut self.p.beat.lanes[slot].steps[pat];
                    if pt.cell == ci {
                        // Vertical drag on the pressed cell adjusts its value. The first few
                        // pixels are ignored so a slightly shaky click still counts as a click.
                        if row[ci].is_on() && pt.travel > 3.0 && d.y != 0.0 {
                            pt.moved = true;
                            pt.acc += -d.y * match mode {
                                SeqMode::Notes => 1.2,
                                SeqMode::Rolls => 1.0 / 12.0,
                                SeqMode::Chance => 0.8,
                            };
                            let whole = pt.acc.trunc();
                            if whole != 0.0 {
                                pt.acc -= whole;
                                let st = &mut row[ci];
                                match mode {
                                    SeqMode::Notes => st.vel = (st.vel as f32 + whole).clamp(1.0, 127.0) as u8,
                                    SeqMode::Rolls => {
                                        let i = ROLL_OPTIONS.iter().position(|r| *r == st.roll.max(1)).unwrap_or(0) as i32;
                                        let ni = (i + whole as i32).clamp(0, ROLL_OPTIONS.len() as i32 - 1);
                                        st.roll = ROLL_OPTIONS[ni as usize];
                                    }
                                    SeqMode::Chance => st.chance = (st.chance as f32 + whole).clamp(5.0, 100.0) as u8,
                                }
                                changed = true;
                            }
                        }
                    } else {
                        // Sideways: paint the same change across cells.
                        pt.moved = true;
                        let before = *row;
                        if pt.turn_on {
                            step_on(&mut row[ci], mode, false);
                        } else {
                            step_off(&mut row[ci], mode);
                            if pt.deferred_off {
                                pt.deferred_off = false;
                                step_off(&mut row[pt.cell], mode);
                            }
                        }
                        changed = *row != before;
                    }
                }
                if changed {
                    self.touch();
                }
            }
        }
        help(ui, &resp, match mode {
            SeqMode::Notes => "Click to add or remove notes, drag a note up/down for velocity, drag sideways to paint. Right-click erases.",
            SeqMode::Rolls => "Click to add or remove rolls, drag up/down to change the roll speed, drag sideways to paint.",
            SeqMode::Chance => "Click to make a step a coin flip, drag up/down to set how likely it is to play.",
        });


        // Draw the keys.
        let playing_pat = self.shared.engine.pattern.load(Ordering::Relaxed) as usize;
        let ph = self.shared.engine.playhead();
        let p = ui.painter();
        // Numbers only fit while the cells are reasonably wide.
        let labels = cell_w >= 15.0;
        let pad = if cell_w >= 24.0 { 2.5 } else { 1.0 };
        for i in 0..len {
            let mut r = Rect::from_min_size(pos2(gx + i as f32 * cell_w, cells.top()), vec2(cell_w, cells.height())).shrink2(vec2(pad, 1.0));
            let st = self.p.beat.lanes[slot].steps[pat][i];
            let beat = self.p.beat.is_beat(i);
            // A wider gap before each beat groups the keys the way the bar is counted.
            if beat && i > 0 && cell_w >= 24.0 {
                r.min.x += 4.0;
            }
            let is_playhead = ph >= 0.0 && ph.floor() as usize == i && playing_pat == pat;
            p.rect_filled(r.translate(vec2(0.0, 1.5)), 4.0, alpha(Color32::BLACK, 0.30));
            p.rect_filled(r, 4.0, if beat { KEY } else { WELL_HI });
            p.line_segment([r.left_top() + vec2(4.0, 1.0), r.right_top() + vec2(-4.0, 1.0)], stroke(1.0, alpha(Color32::WHITE, 0.10)));
            if st.is_on() {
                let v = st.vel as f32 / 127.0;
                let h = (r.height() - 6.0) * (0.25 + 0.75 * v);
                let fr = Rect::from_min_max(pos2(r.left() + 3.0, r.bottom() - 3.0 - h), pos2(r.right() - 3.0, r.bottom() - 3.0));
                let c = mix(dim(col, 0.6), col, v);
                if st.chance < 100 {
                    p.rect_filled(fr, 2.5, alpha(c, 0.15 + 0.5 * st.chance as f32 / 100.0));
                    p.rect_stroke(fr, 2.5, stroke(1.2, c), StrokeKind::Inside);
                    if mode == SeqMode::Chance && labels {
                        p.text(fr.center(), Align2::CENTER_CENTER, st.chance.to_string(), font(8.5), TEXT);
                    }
                } else {
                    p.rect_filled(fr, 2.5, c);
                }
                if st.roll > 1 {
                    let n = st.roll as usize;
                    for j in 0..n {
                        let x = fr.left() + 2.0 + (fr.width() - 4.0) * (j as f32 + 0.5) / n as f32;
                        p.line_segment([pos2(x, fr.bottom() - 3.0), pos2(x, fr.bottom() - 9.0)], stroke(1.3, WELL));
                    }
                    if mode == SeqMode::Rolls && labels {
                        p.text(pos2(fr.center().x, fr.top() + 7.0), Align2::CENTER_CENTER, format!("×{n}"), font(8.5), WELL);
                    }
                }
            }
            if is_playhead {
                p.rect_stroke(r, 4.0, stroke(1.8, Color32::WHITE), StrokeKind::Inside);
            }
        }

        // Groove mode + individual settings.
        let gx2 = gx + GRID_W + 10.0;
        let r = Rect::from_min_size(pos2(gx2, cy - 11.0), vec2(24.0, 22.0));
        let ind = self.p.beat.lanes[slot].groove_individual;
        let resp = letter_toggle(ui, r, ("gmode", slot), if ind { "I" } else { "G" }, ind, col);
        if resp.clicked() {
            let lane = &mut self.p.beat.lanes[slot];
            lane.groove_individual = !ind;
            if !ind {
                lane.groove = self.p.beat.groove;
            }
            self.touch();
        }
        help(ui, &resp, "Groove mode: follow the Global groove (G) or use Individual settings for this lane (I).");
        if ind {
            let r = Rect::from_min_size(pos2(gx2 + 30.0, cy - 10.0), vec2(96.0, 20.0));
            let kind = self.p.beat.lanes[slot].groove.kind;
            let resp = ui.interact(r, ui.id().with(("gkind", slot)), Sense::click());
            well(ui.painter(), r, 3.0, LCD);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, kind.label(), mono(8.3), if resp.hovered() { Color32::WHITE } else { AMBER });
            if resp.clicked() || resp.secondary_clicked() {
                self.p.beat.lanes[slot].groove.kind = cycle(&GrooveKind::ALL, kind, resp.secondary_clicked());
                self.touch();
            }
            help(ui, &resp, "Groove type for this lane. Click for the next one, right-click for the previous.");
            let r = Rect::from_min_size(pos2(gx2 + 132.0, cy - 9.0), vec2(82.0, 18.0));
            let mut v = self.p.beat.lanes[slot].groove.amount;
            let resp = hslider(ui, r, ("gamt", slot), &mut v, 0.0, 1.0, 0.0, col);
            if resp.changed() {
                self.p.beat.lanes[slot].groove.amount = v;
                self.touch();
            }
            help(ui, &resp, &format!("Groove amount for this lane: {:.0}%", v * 100.0));
        }

        // Nudge.
        let r = Rect::from_min_size(pos2(row.right() - 46.0, row.top() - 1.0), vec2(44.0, 52.0));
        kn!(self, ui, r, ("nudge", slot), self.p.beat.lanes[slot].nudge, -0.5, 0.5, 0.0, col, "NUDGE",
            format!("Nudge: {:+.0}% of a step — push the lane ahead of or behind the beat.", self.p.beat.lanes[slot].nudge * 100.0));
    }

    fn beat_panel(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let x0 = rect.left() + MARGIN;
        let y0 = rect.top();
        let gx = rect.left() + GRID_X;
        let gx2 = gx + GRID_W + 10.0;
        let len = self.p.beat.steps();
        let group_len = self.p.beat.sig.group();
        let cell_w = GRID_W / len as f32;
        let pat = self.p.beat.show.min(NUM_PATTERNS - 1);

        // Running light under the lanes.
        {
            let playing_pat = self.shared.engine.pattern.load(Ordering::Relaxed) as usize;
            let ph = self.shared.engine.playhead();
            let p = ui.painter();
            for i in 0..len {
                let on = ph >= 0.0 && ph.floor() as usize == i && playing_pat == pat;
                let c = pos2(gx + (i as f32 + 0.5) * cell_w, y0 + 9.0);
                if self.p.beat.is_beat(i) || on {
                    led(p, c, 2.4, ACCENT, on as u8 as f32);
                } else {
                    p.circle_filled(c, 1.2, PLATE_LO);
                }
            }
        }

        // Accentuator.
        let graph = Rect::from_min_size(pos2(gx, y0 + 24.0), vec2(GRID_W, 46.0));
        well(ui.painter(), graph, 4.0, LCD);
        for i in 1..len {
            if self.p.beat.is_beat(i) {
                let x = graph.left() + i as f32 * cell_w;
                ui.painter().line_segment([pos2(x, graph.top() + 3.0), pos2(x, graph.bottom() - 3.0)], stroke(1.0, alpha(AMBER, 0.18)));
            }
        }
        let pts: Vec<Pos2> = (0..=len * 4)
            .map(|i| {
                let s = i as f32 / 4.0;
                let v = self.p.beat.accent_at(s);
                pos2(graph.left() + s * cell_w + cell_w * 0.5 - cell_w * 0.5 * (i == 0) as u8 as f32, graph.bottom() - 5.0 - (graph.height() - 10.0) * v)
            })
            .collect();
        ui.painter_at(graph).add(Shape::line(pts, stroke(1.6, AMBER)));
        legend(ui.painter(), pos2(x0 + 8.0, y0 + 34.0), Align2::LEFT_CENTER, "ACCENTUATOR");
        let r = icon_button(ui, Rect::from_min_size(pos2(x0 + 6.0, y0 + 44.0), vec2(26.0, 26.0)), "acc-dice", Icon::Dice, false, ACCENT);
        if r.clicked() {
            for a in self.p.beat.accent.iter_mut() {
                *a = if self.rng.f32() < 0.35 { 0.0 } else { (self.rng.f32() * 2.0 - 1.0) * 0.8 };
            }
            self.touch();
        }
        help(ui, &r, "Random accents for a fun variation.");
        let r = icon_button(ui, Rect::from_min_size(pos2(x0 + 36.0, y0 + 44.0), vec2(26.0, 26.0)), "acc-reset", Icon::Refresh, false, ACCENT);
        if r.clicked() {
            self.p.beat.accent = [0.0; 4];
            self.touch();
        }
        help(ui, &r, "Reset the Accentuator.");
        for i in 0..4 {
            let r = Rect::from_min_size(pos2(gx + i as f32 * (GRID_W / 4.0), y0 + 80.0), vec2(GRID_W / 4.0 - 64.0, 18.0));
            let mut v = self.p.beat.accent[i];
            let resp = hslider(ui, r, ("accent", i), &mut v, -1.0, 1.0, 0.0, ACCENT);
            if resp.changed() {
                self.p.beat.accent[i] = v;
                self.touch();
            }
            ui.painter().text(pos2(r.right() + 8.0, r.center().y), Align2::LEFT_CENTER, ACCENT_LABELS[i], font(9.0), INK_DIM);
            help(ui, &resp, &format!("Accent every {} note: {:+.0}%. Right of centre accents the on-beats, left the off-beats.", ACCENT_LABELS[i], v * 100.0));
        }

        // Global groove, beside the accentuator.
        legend(ui.painter(), pos2(gx2 + 2.0, y0 + 16.0), Align2::LEFT_CENTER, "GROOVE");
        let r = Rect::from_min_size(pos2(gx2, y0 + 26.0), vec2(126.0, 20.0));
        let kind = self.p.beat.groove.kind;
        let resp = ui.interact(r, ui.id().with("groove-kind"), Sense::click());
        well(ui.painter(), r, 3.0, LCD);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, kind.label(), mono(8.8), if resp.hovered() { Color32::WHITE } else { AMBER });
        if resp.clicked() || resp.secondary_clicked() {
            self.p.beat.groove.kind = cycle(&GrooveKind::ALL, kind, resp.secondary_clicked());
            self.touch();
        }
        help(ui, &resp, "Global groove type. Click for the next one, right-click for the previous.");
        let r = Rect::from_min_max(pos2(gx2 + 134.0, y0 + 27.0), pos2(rect.right() - MARGIN, y0 + 45.0));
        let mut v = self.p.beat.groove.amount;
        let resp = hslider(ui, r, "groove-amt", &mut v, 0.0, 1.0, 0.0, ACCENT);
        if resp.changed() {
            self.p.beat.groove.amount = v;
            self.touch();
        }
        help(ui, &resp, &format!("Global groove amount: {:.0}%", v * 100.0));
        for (l, bx, w, ind, tip) in [
            ("All global", 0.0, 126.0, false, "Set every lane to follow the global groove."),
            ("All individual", 134.0, 150.0, true, "Give every lane its own groove settings (starting from the global ones)."),
        ] {
            let b = Rect::from_min_size(pos2(gx2 + bx, y0 + 54.0), vec2(w, 22.0));
            let resp = button(ui, b, ("gall", ind), l, false, ACCENT);
            if resp.clicked() {
                let g = self.p.beat.groove;
                for lane in self.p.beat.lanes.iter_mut() {
                    if ind && !lane.groove_individual {
                        lane.groove = g;
                    }
                    lane.groove_individual = ind;
                }
                self.touch();
            }
            help(ui, &resp, tip);
        }

        // --- Printed groups along the bottom ---
        let gy = y0 + 122.0;
        let gh = rect.bottom() - 10.0 - gy;
        let r1 = gy + 20.0;
        let r2 = gy + 56.0;

        // Pattern.
        let g = Rect::from_min_size(pos2(x0, gy), vec2(520.0, gh));
        group(ui.painter(), g, "PATTERN");
        let mut x = g.left() + 14.0;
        legend(ui.painter(), pos2(x, r1 + 12.0), Align2::LEFT_CENTER, "SHOW");
        x += 42.0;
        for (i, l) in ["A", "B"].iter().enumerate() {
            let b = Rect::from_min_size(pos2(x, r1), vec2(32.0, 24.0));
            let resp = button(ui, b, ("show", i), l, self.p.beat.show == i, ACCENT);
            if resp.clicked() {
                self.p.beat.show = i;
                self.touch();
            }
            help(ui, &resp, "Show (and, with the chain off, play) this pattern.");
            x += 35.0;
        }
        let b = Rect::from_min_size(pos2(x + 4.0, r1), vec2(72.0, 24.0));
        let resp = button(ui, b, "follow", "FOLLOW", self.p.beat.follow, ACCENT);
        if resp.clicked() {
            self.p.beat.follow ^= true;
        }
        help(ui, &resp, "Follow: the display switches to whichever pattern is currently playing.");
        if self.p.beat.follow && self.p.beat.chain != Chain::Off && self.shared.engine.playhead() >= 0.0 && self.paint.is_none() {
            let playing = self.shared.engine.pattern.load(Ordering::Relaxed) as usize;
            if playing != self.p.beat.show {
                self.p.beat.show = playing;
            }
        }
        x += 100.0;
        legend(ui.painter(), pos2(x, r1 + 12.0), Align2::LEFT_CENTER, "CHAIN");
        x += 46.0;
        for (c, l, w) in [(Chain::Off, "OFF", 44.0), (Chain::AB, "AB", 40.0), (Chain::AAAB, "AAAB", 58.0)] {
            let b = Rect::from_min_size(pos2(x, r1), vec2(w, 24.0));
            let resp = button(ui, b, ("chain", l), l, self.p.beat.chain == c, ACCENT);
            if resp.clicked() {
                self.p.beat.chain = c;
                self.touch();
            }
            help(ui, &resp, "Pattern chain: play one pattern, alternate A and B, or play A three times then B.");
            x += w + 3.0;
        }
        // Time signature.
        let mut x = g.left() + 14.0;
        legend(ui.painter(), pos2(x, r2 + 12.0), Align2::LEFT_CENTER, "TIME");
        x += 42.0;
        let sig = self.p.beat.sig;
        let b = Rect::from_min_size(pos2(x, r2), vec2(32.0, 24.0));
        let resp = button(ui, b, "sig-num", &sig.num.to_string(), false, ACCENT);
        if resp.clicked() || resp.secondary_clicked() {
            let (lo, hi) = (TimeSig::min_num(sig.den), TimeSig::max_num(sig.den));
            self.p.beat.sig.num = if resp.secondary_clicked() {
                if sig.num <= lo { hi } else { sig.num - 1 }
            } else if sig.num >= hi {
                lo
            } else {
                sig.num + 1
            };
            self.touch();
        }
        help(ui, &resp, &format!("Beats per bar ({}/{} = {} steps). Click for one more, right-click for one fewer.", sig.num, sig.den, sig.steps()));
        ui.painter().text(pos2(x + 38.5, r2 + 12.0), Align2::CENTER_CENTER, "/", font(12.0), INK_DIM);
        let b = Rect::from_min_size(pos2(x + 45.0, r2), vec2(32.0, 24.0));
        let resp = button(ui, b, "sig-den", &sig.den.to_string(), false, ACCENT);
        if resp.clicked() || resp.secondary_clicked() {
            self.p.beat.sig.den = cycle(&TimeSig::DENS, sig.den, resp.secondary_clicked());
            self.p.beat.sig.sanitize();
            self.touch();
        }
        help(ui, &resp, "Note value of a beat: quarters, eighths or sixteenths. Steps are always sixteenth notes; a bar holds up to 32 of them.");
        ui.painter().text(
            pos2(x + 90.0, r2 + 12.0),
            Align2::LEFT_CENTER,
            format!("{} steps a bar — set the same signature in the host", sig.steps()),
            font(9.0),
            INK_DIM,
        );

        // Edit mode.
        let g = Rect::from_min_size(pos2(x0 + 534.0, gy), vec2(250.0, gh));
        group(ui.painter(), g, "DRAW");
        let mut x = g.left() + 14.0;
        for (m, l, w, tip) in [
            (SeqMode::Notes, "NOTES", 70.0, "Edit notes and velocities."),
            (SeqMode::Rolls, "ROLLS", 70.0, "Edit rolls: several fast hits within one step."),
            (SeqMode::Chance, "CHANCE", 76.0, "Edit chance: how likely each step is to play."),
        ] {
            let b = Rect::from_min_size(pos2(x, r1), vec2(w, 24.0));
            let resp = button(ui, b, ("mode", l), l, self.seq_mode == m, GOOD);
            if resp.clicked() {
                self.seq_mode = m;
            }
            help(ui, &resp, tip);
            x += w + 3.0;
        }
        for (i, line) in match self.seq_mode {
            SeqMode::Notes => ["Click a step to add or remove a note.", "Drag up or down for velocity."],
            SeqMode::Rolls => ["Click a step to add or remove a roll.", "Drag up or down for its speed."],
            SeqMode::Chance => ["Click a note to make it a coin flip.", "Drag up or down for the odds."],
        }
        .iter()
        .enumerate()
        {
            ui.painter().text(pos2(g.left() + 14.0, r2 + 5.0 + i as f32 * 15.0), Align2::LEFT_CENTER, *line, font(9.0), INK_DIM);
        }

        // Pattern tools.
        let g = Rect::from_min_size(pos2(x0 + 798.0, gy), vec2(280.0, gh));
        group(ui.painter(), g, "TOOLS");
        for (l, tip, action) in [
            ("A > B", "Copy pattern A to pattern B.", 0),
            ("Clear", "Clear the shown pattern.", 1),
            ("Mutate", "Mutate: nudge a few notes of the shown pattern for a variation.", 2),
            ("Euclid", "Rebuild every lane as an evenly spaced (Euclidean) rhythm with the same number of hits.", 3),
        ] {
            let b = Rect::from_min_size(
                pos2(g.left() + 14.0 + (action % 2) as f32 * 128.0, if action < 2 { r1 } else { r2 }),
                vec2(124.0, 24.0),
            );
            let resp = button(ui, b, ("tool", l), l, false, ACCENT);
            if resp.clicked() {
                let group = group_len;
                for lane in self.p.beat.lanes.iter_mut() {
                    match action {
                        0 => lane.steps[1] = lane.steps[0],
                        1 => lane.steps[pat] = [Step::default(); MAX_STEPS],
                        2 => {
                            for i in 0..len {
                                let r = self.rng.f32();
                                let st = &mut lane.steps[pat][i];
                                if st.is_on() && i % group != 0 && r < 0.12 {
                                    *st = Step::default();
                                } else if st.is_on() && r < 0.4 {
                                    st.vel = (st.vel as i32 + self.rng.i32(-18..18)).clamp(20, 127) as u8;
                                } else if !st.is_on() && r < 0.05 && lane.steps[pat][..len].iter().any(|s| s.is_on()) {
                                    lane.steps[pat][i] = Step::on(50 + self.rng.u8(0..40));
                                }
                            }
                        }
                        _ => {
                            let n = lane.steps[pat][..len].iter().filter(|s| s.is_on()).count();
                            if n > 0 {
                                let first = lane.steps[pat][..len].iter().position(|s| s.is_on()).unwrap_or(0);
                                lane.steps[pat][..len].copy_from_slice(&presets::euclid(n, first, 100, len)[..len]);
                            }
                        }
                    }
                }
                self.touch();
            }
            help(ui, &resp, tip);
        }

        // What plays the kit, and how to hand this beat to the host.
        let g = Rect::from_min_max(pos2(x0 + 1092.0, gy), pos2(rect.right() - MARGIN, gy + gh));
        group(ui.painter(), g, "PLAYED BY");
        let midi = self.p.midi_only;
        {
            let p = ui.painter();
            led(p, pos2(g.left() + 20.0, r1 + 6.0), 3.2, if midi { AMBER } else { GOOD }, 1.0);
            p.text(pos2(g.left() + 32.0, r1 + 6.0), Align2::LEFT_CENTER, if midi { "MIDI IN" } else { "SEQUENCER" }, font(11.0), INK);
            for (i, line) in if midi {
                ["The host plays the pads with notes C1–G1.", "This beat only runs from Taygete's own play key."]
            } else {
                ["This beat plays whenever the host plays.", "To edit it in the host, drag it out and switch to MIDI in."]
            }
            .iter()
            .enumerate()
            {
                p.text(pos2(g.left() + 14.0, r1 + 26.0 + i as f32 * 15.0), Align2::LEFT_CENTER, *line, font(9.0), INK_DIM);
            }
        }
        let by = g.bottom() - 34.0;
        let resp = drag_handle(ui, Rect::from_min_size(pos2(g.left() + 14.0, by), vec2(128.0, 24.0)), "beat-drag-page", "Drag beat to host");
        if resp.drag_started() {
            self.drag_beat_out();
        } else if resp.clicked() {
            self.export_midi();
        }
        help(ui, &resp, "Drag this onto a track or clip slot in your DAW to drop the beat as a MIDI clip. Click to save it as a file instead.");
        let b = Rect::from_min_max(pos2(g.left() + 150.0, by), pos2(g.right() - 14.0, by + 24.0));
        let resp = button(ui, b, "midi-only", if midi { "Use the sequencer" } else { "Switch to MIDI in" }, false, ACCENT);
        if resp.clicked() {
            self.p.midi_only = !midi;
            self.touch();
        }
        help(ui, &resp, "Choose what plays the kit while the host runs: the built-in sequencer, or only notes from the host (C1–G1). Same as the switch in the header.");
    }

    /// Floating editor for a slot's sample region, fades, stereo mode and phase.
    pub(crate) fn sample_editor_window(&mut self, ctx: &egui::Context) {
        let Some(slot) = self.sample_editor else { return };
        let col = self.slot_color(slot);
        let mut open = true;
        let peaks = self.overview(slot).to_vec();
        let name = self.p.slots[slot].sample.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| "Empty".into());
        let seconds = self.p.slots[slot]
            .sample
            .as_ref()
            .and_then(|s| library::global().store.get(&s.path))
            .map(|d| d.seconds())
            .unwrap_or(0.0);
        let before = self.p.slots[slot].clone();
        egui::Window::new(format!("Sample · pad {}", slot + 1))
            .id(egui::Id::new("sample-editor"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(pos2(420.0, 170.0))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.label(egui::RichText::new(format!("{name}   ·   {:.0} ms", seconds * 1000.0)).size(13.5).color(INK_DIM));
                let (r, resp) = ui.allocate_exact_size(vec2(520.0, 130.0), Sense::click_and_drag());
                let s = &mut self.p.slots[slot];
                let p = ui.painter_at(r);
                p.rect_filled(r, 4.0, SCREEN);
                waveform(&p, r.shrink(4.0), &peaks, dim(col, 0.45));
                let x_of = |v: f32| r.left() + 4.0 + (r.width() - 8.0) * v;
                // Drag the nearer of the two markers.
                if resp.dragged() || resp.clicked() {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let v = ((pos.x - r.left() - 4.0) / (r.width() - 8.0)).clamp(0.0, 1.0);
                        if (v - s.start).abs() < (v - s.end).abs() {
                            s.start = v.min(s.end - 0.01).max(0.0);
                        } else {
                            s.end = v.max(s.start + 0.01).min(1.0);
                        }
                    }
                }
                let region = Rect::from_min_max(pos2(x_of(s.start), r.top()), pos2(x_of(s.end), r.bottom()));
                p.rect_filled(region, 0.0, alpha(col, 0.10));
                if !peaks.is_empty() {
                    let n = peaks.len();
                    let a = ((s.start * n as f32) as usize).min(n - 1);
                    let b = ((s.end * n as f32).ceil() as usize).clamp(a + 1, n);
                    let sub = Rect::from_min_max(pos2(x_of(a as f32 / n as f32), r.top() + 4.0), pos2(x_of(b as f32 / n as f32), r.bottom() - 4.0));
                    // Same scale as the full view so the highlight lines up.
                    let max = peaks.iter().cloned().fold(1e-6f32, f32::max);
                    let w = sub.width() / (b - a) as f32;
                    for (i, v) in peaks[a..b].iter().enumerate() {
                        let h = (v / max).sqrt() * sub.height() * 0.5;
                        let x = sub.left() + (i as f32 + 0.5) * w;
                        p.line_segment([pos2(x, sub.center().y - h.max(0.5)), pos2(x, sub.center().y + h.max(0.5))], stroke(1.6, col));
                    }
                }
                // Fades.
                let fi = region.width() * s.fade_in;
                let fo = region.width() * s.fade_out;
                p.line_segment([region.left_bottom(), pos2(region.left() + fi, region.top())], stroke(1.2, TEXT));
                p.line_segment([pos2(region.right() - fo, region.top()), region.right_bottom()], stroke(1.2, TEXT));
                for x in [region.left(), region.right()] {
                    p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], stroke(1.5, Color32::WHITE));
                }
                ui.add_space(4.0);
                egui::Grid::new("sample-editor-grid").num_columns(4).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
                    ui.label("Start");
                    ui.add(egui::Slider::new(&mut s.start, 0.0..=0.99).show_value(false));
                    ui.label("End");
                    ui.add(egui::Slider::new(&mut s.end, 0.01..=1.0).show_value(false));
                    ui.end_row();
                    ui.label("Fade in");
                    ui.add(egui::Slider::new(&mut s.fade_in, 0.0..=1.0).show_value(false));
                    ui.label("Fade out");
                    ui.add(egui::Slider::new(&mut s.fade_out, 0.0..=1.0).show_value(false));
                    ui.end_row();
                });
                if s.end < s.start + 0.01 {
                    s.end = (s.start + 0.01).min(1.0);
                }
                ui.horizontal(|ui| {
                    ui.label("Stereo");
                    for m in StereoMode::ALL {
                        ui.selectable_value(&mut s.stereo, m, m.label());
                    }
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut s.invert, "Invert phase");
                    ui.checkbox(&mut s.reverse, "Reverse");
                    if ui.button("Reset region").clicked() {
                        s.start = 0.0;
                        s.end = 1.0;
                        s.fade_in = 0.0;
                        s.fade_out = 0.0;
                    }
                    if ui.button("Audition").clicked() {
                        self.pending_triggers.push(slot);
                    }
                });
            });
        if self.p.slots[slot] != before {
            self.touch();
        }
        if !open {
            self.sample_editor = None;
        }
    }
}
