//! The pad deck along the bottom: eight pad modules and the kit block.

use std::sync::atomic::Ordering;
use std::time::Instant;

use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, Rect, Sense, StrokeKind};

use super::widgets::*;
use super::{Gui, MARGIN, STRIP_W};
use crate::engine::Command;
use crate::model::*;

/// The note that plays a pad, as hosts name it (36 = C1).
pub(crate) fn note_name(slot: usize) -> &'static str {
    ["C1", "C#1", "D1", "D#1", "E1", "F1", "F#1", "G1"][slot % 8]
}

impl Gui {
    /// How brightly a pad is lit by its last hit, 0..1.
    pub(crate) fn slot_flash(&mut self, slot: usize) -> f32 {
        let hits = self.shared.engine.slot_hits[slot].load(Ordering::Relaxed);
        if hits != self.last_hits[slot].0 {
            self.last_hits[slot] = (hits, Instant::now());
        }
        (1.0 - self.last_hits[slot].1.elapsed().as_secs_f32() / 0.18).clamp(0.0, 1.0)
    }

    pub(crate) fn pad_deck(&mut self, ui: &mut egui::Ui, rect: Rect) {
        {
            let p = ui.painter();
            p.line_segment([rect.left_top(), rect.right_top()], stroke(1.0, PLATE_LO));
            p.line_segment([rect.left_top() + vec2(0.0, 1.0), rect.right_top() + vec2(0.0, 1.0)], stroke(1.0, PLATE_HI));
        }
        let shift = ui.input(|i| i.modifiers.shift);
        let step = if shift { 5 } else { 1 };
        let midi_mode = self.p.midi_only;

        for slot in 0..NUM_SLOTS {
            let x0 = rect.left() + MARGIN + slot as f32 * STRIP_W;
            let y0 = rect.top();
            let col = self.slot_color(slot);
            let hot = self.hot_swap.as_ref().map(|h| h.slot) == Some(slot);
            let has = self.p.slots[slot].sample.is_some();
            let flash = self.slot_flash(slot);
            if slot > 0 {
                let p = ui.painter();
                p.line_segment([pos2(x0 - 1.0, y0 + 10.0), pos2(x0 - 1.0, rect.bottom() - 10.0)], stroke(1.0, PLATE_LO));
                p.line_segment([pos2(x0, y0 + 10.0), pos2(x0, rect.bottom() - 10.0)], stroke(1.0, PLATE_HI));
            }
            if hot {
                ui.painter().rect_stroke(
                    Rect::from_min_max(pos2(x0 + 3.0, y0 + 4.0), pos2(x0 + STRIP_W - 4.0, rect.bottom() - 4.0)),
                    6.0,
                    stroke(2.0, ACCENT),
                    StrokeKind::Inside,
                );
            }

            // Printed header: pad number, the note that plays it, what is loaded.
            {
                let p = ui.painter();
                p.text(pos2(x0 + 12.0, y0 + 18.0), Align2::LEFT_CENTER, (slot + 1).to_string(), font(13.0), INK);
                let chip = Rect::from_min_size(pos2(x0 + 28.0, y0 + 9.0), vec2(36.0, 18.0));
                // The note is what matters when the host plays the kit, so it lights up then.
                if midi_mode {
                    p.rect_filled(chip, 3.0, WELL);
                    p.text(chip.center(), Align2::CENTER_CENTER, note_name(slot), mono(9.5), AMBER);
                } else {
                    p.rect_stroke(chip, 3.0, stroke(1.0, INK_DIM), StrokeKind::Inside);
                    p.text(chip.center(), Align2::CENTER_CENTER, note_name(slot), mono(9.5), INK_DIM);
                }
            }

            // The pad: a rubber key that lights when it is hit.
            let pad = Rect::from_min_size(pos2(x0 + 10.0, y0 + 37.0), vec2(92.0, 79.0));
            let resp = ui.interact(pad, ui.id().with(("pad", slot)), Sense::click());
            {
                let p = ui.painter();
                well(p, pad.expand(3.0), 9.0, WELL);
                let rubber = mix(Color32::from_rgb(58, 56, 53), col, if has { 0.42 } else { 0.10 });
                let lit = mix(rubber, mix(col, Color32::WHITE, 0.25), flash);
                let face = cap(p, pad, 7.0, if resp.hovered() { mix(lit, Color32::WHITE, 0.08) } else { lit }, resp.is_pointer_button_down_on());
                p.rect_stroke(face.shrink(5.0), 4.0, stroke(1.0, alpha(Color32::WHITE, 0.10)), StrokeKind::Inside);
                led(p, pos2(face.right() - 12.0, face.top() + 12.0), 3.0, col, if has { 0.25 + 0.75 * flash } else { 0.0 });
                p.text(
                    pos2(face.left() + 10.0, face.bottom() - 13.0),
                    Align2::LEFT_CENTER,
                    self.p.slots[slot].sample.as_ref().map(|s| s.category.short()).unwrap_or("—"),
                    font(10.5),
                    alpha(Color32::WHITE, if has { 0.92 } else { 0.4 }),
                );
            }
            if resp.clicked() {
                self.shared.engine.send(Command::Trigger { slot, vel: 0.9 });
            }
            help(ui, &resp, &format!("Click to play this pad — or send it the note {} from the host. Right-click for more.", note_name(slot)));
            let mut pad_action: Option<usize> = None;
            resp.context_menu(|ui| {
                for (i, label) in ["Show on the chart", "Clear pad", "Reset sound settings"].iter().enumerate() {
                    if ui.button(*label).clicked() {
                        pad_action = Some(i);
                        ui.close_menu();
                    }
                }
            });
            match pad_action {
                Some(0) => {
                    if let Some(i) = self.slot_lib_index(slot) {
                        if self.playground.is_none() {
                            self.tab = super::Tab::Browse;
                        }
                        self.selected = Some(i);
                        self.sim = self.make_sim(i);
                        self.view.center = self.points[i as usize];
                        self.view.zoom = self.view.zoom.max(3.0);
                    } else {
                        self.set_status("This sample is not in the library (its folder may have been removed).");
                    }
                }
                Some(1) => {
                    let s = &mut self.p.slots[slot];
                    s.sample = None;
                    s.wander_pool.clear();
                    self.slot_sims[slot] = None;
                    self.touch();
                }
                Some(2) => {
                    let old = std::mem::take(&mut self.p.slots[slot]);
                    self.p.slots[slot].sample = old.sample;
                    self.touch();
                }
                _ => {}
            }

            // Volume fader.
            let vr = Rect::from_min_size(pos2(x0 + 108.0, y0 + 34.0), vec2(22.0, 84.0));
            let mut vol = self.p.slots[slot].volume;
            let r = vslider(ui, vr, ("vol", slot), &mut vol, 0.0, 1.25, 0.8, col);
            if r.changed() {
                self.p.slots[slot].volume = vol;
                self.touch();
            }
            help(ui, &r, "Pad volume. Hold Shift for fine adjustment, double-click to reset.");

            // Mute / solo / lock.
            let kx = x0 + 135.0;
            let r = letter_toggle(ui, Rect::from_min_size(pos2(kx, y0 + 36.0), vec2(27.0, 22.0)), ("mute", slot), "M", self.p.slots[slot].mute, WARN);
            if r.clicked() {
                self.p.slots[slot].mute ^= true;
                self.touch();
            }
            help(ui, &r, "Mute this pad.");
            let r = letter_toggle(ui, Rect::from_min_size(pos2(kx, y0 + 62.0), vec2(27.0, 22.0)), ("solo", slot), "S", self.p.slots[slot].solo, GOOD);
            if r.clicked() {
                self.p.slots[slot].solo ^= true;
                self.touch();
            }
            help(ui, &r, "Solo this pad.");
            let r = icon_button(ui, Rect::from_min_size(pos2(kx + 1.0, y0 + 90.0), vec2(25.0, 26.0)), ("lock", slot), Icon::Lock, self.p.slots[slot].lock, ACCENT);
            if r.clicked() {
                self.p.slots[slot].lock ^= true;
                self.touch();
            }
            help(ui, &r, "Lock: protect this pad from kit-wide changes (kit similarity, random kit, combiner).");

            // Name strip with the similar-sample steppers either side.
            let ny = y0 + 126.0;
            let r = icon_button(ui, Rect::from_min_size(pos2(x0 + 6.0, ny), vec2(20.0, 22.0)), ("sprev", slot), Icon::Left, false, col);
            if r.clicked() {
                self.slot_step(slot, -step, true);
            }
            help(ui, &r, "Swap in the previous similar sample (Shift: jump 5).");
            let r = icon_button(ui, Rect::from_min_size(pos2(x0 + STRIP_W - 27.0, ny), vec2(20.0, 22.0)), ("snext", slot), Icon::Right, false, col);
            if r.clicked() {
                self.slot_step(slot, step, true);
            }
            help(ui, &r, "Swap in the next similar sample (Shift: jump 5).");
            let strip = Rect::from_min_max(pos2(x0 + 28.0, ny), pos2(x0 + STRIP_W - 29.0, ny + 22.0));
            well(ui.painter(), strip, 3.0, Color32::from_rgb(20, 16, 11));
            // Flagged when the file could not be loaded.
            let missing = has && self.overview(slot).is_empty();
            let name = self.p.slots[slot].sample.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| "—".into());
            text_clipped(
                ui,
                strip.shrink2(vec2(6.0, 0.0)),
                &if missing { format!("missing: {name}") } else { name },
                8.8,
                if missing { BAD } else { AMBER },
            );

            // Hot swap and load.
            let by = y0 + 155.0;
            let r = button(ui, Rect::from_min_size(pos2(x0 + 9.0, by), vec2(82.0, 22.0)), ("hotswap", slot), "HOT SWAP", hot, ACCENT);
            if r.clicked() {
                if hot {
                    self.hot_swap = None;
                } else {
                    self.begin_hot_swap(slot);
                }
            }
            help(ui, &r, "Hot swap: every sample you pick on the chart is loaded into this pad right away, so you hear it in the beat. Press again to keep it.");
            let lr = Rect::from_min_size(pos2(x0 + 95.0, by), vec2(66.0, 22.0));
            match self.selected.filter(|_| self.hot_swap.is_none()) {
                Some(sel) => {
                    let r = button(ui, lr, ("load", slot), "LOAD", false, ACCENT);
                    if r.clicked() {
                        self.load_into_slot(slot, sel as usize);
                        self.slot_sims[slot] = None;
                        if !self.shared.engine.is_running() {
                            self.pending_triggers.push(slot);
                        }
                    }
                    help(ui, &r, "Load the sample selected on the chart into this pad.");
                }
                None => {
                    let p = ui.painter();
                    p.rect_stroke(lr, 4.0, stroke(1.0, alpha(INK_DIM, 0.4)), StrokeKind::Inside);
                    p.text(lr.center(), Align2::CENTER_CENTER, "LOAD", font(10.0), alpha(INK_DIM, 0.55));
                }
            }
        }

        // --- Kit block: where the kit sits on the chart, and kit-wide moves ---
        let kx = rect.left() + MARGIN + NUM_SLOTS as f32 * STRIP_W;
        let area = Rect::from_min_max(pos2(kx, rect.top()), pos2(rect.right() - MARGIN, rect.bottom()));
        {
            let p = ui.painter();
            p.line_segment([pos2(kx - 1.0, area.top() + 10.0), pos2(kx - 1.0, area.bottom() - 10.0)], stroke(1.0, PLATE_LO));
            p.line_segment([pos2(kx, area.top() + 10.0), pos2(kx, area.bottom() - 10.0)], stroke(1.0, PLATE_HI));
            p.text(pos2(area.center().x, area.top() + 18.0), Align2::CENTER_CENTER, "KIT SIMILARITY", font(9.0), INK_DIM);
        }
        let c = pos2(area.center().x, area.top() + 86.0);
        let radius = 50.0;
        {
            let p = ui.painter();
            // A porthole onto the chart.
            p.circle_filled(c + vec2(0.0, 1.0), radius + 4.0, PLATE_HI);
            p.circle_filled(c, radius + 3.5, PLATE_LO);
            p.circle_filled(c, radius, SCREEN);
            p.circle_stroke(c, radius * 0.5, stroke(1.0, alpha(SCREEN_LINE, 0.7)));
            p.line_segment([c - vec2(radius, 0.0), c + vec2(radius, 0.0)], stroke(1.0, alpha(SCREEN_LINE, 0.7)));
            p.line_segment([c - vec2(0.0, radius), c + vec2(0.0, radius)], stroke(1.0, alpha(SCREEN_LINE, 0.7)));
            for s in 0..NUM_SLOTS {
                if let Some(q) = self.slot_lib_index(s).and_then(|i| self.points.get(i as usize)) {
                    let v = vec2(q[0] - 0.5, q[1] - 0.5) * 2.0 * (radius - 8.0);
                    // The chart is square, the porthole round: pull the corners in.
                    let v = if v.length() > radius - 6.0 { v.normalized() * (radius - 6.0) } else { v };
                    p.circle_filled(c + v, 3.4, self.slot_color(s));
                }
            }
        }
        let r = icon_button(ui, Rect::from_center_size(c - vec2(radius + 19.0, 0.0), vec2(26.0, 36.0)), "kit-prev", Icon::Left, false, ACCENT);
        if r.clicked() {
            self.kit_step(-step);
        }
        help(ui, &r, "Kit similarity: step every unlocked pad back along its similarity list (Shift: 5 steps).");
        let r = icon_button(ui, Rect::from_center_size(c + vec2(radius + 19.0, 0.0), vec2(26.0, 36.0)), "kit-next", Icon::Right, false, ACCENT);
        if r.clicked() {
            self.kit_step(step);
        }
        help(ui, &r, "Kit similarity: move every unlocked pad to a similar sound, respecting the current filter (Shift: 5 steps).");
        let b = Rect::from_center_size(pos2(c.x, area.top() + 166.0), vec2(126.0, 22.0));
        let r = button(ui, b, "kit-dice", "RANDOM KIT", false, ACCENT);
        if r.clicked() {
            self.random_kit(false);
        }
        help(ui, &r, "Random kit: give every unlocked pad a random sample of its type from the filtered set.");
    }
}
