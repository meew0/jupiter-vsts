//! Playground mode: the Beat Combiner and the Sample Combiner.
//!
//! Entering takes a snapshot of the project; Cancel restores it exactly.

use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, Pos2, Rect, Sense, StrokeKind};

use super::widgets::*;
use super::{Gui, MARGIN};
use crate::model::*;
use crate::presets;

const N_VARIATIONS: usize = 6;
const N_FROM_PRESETS: usize = 6;
const N_SIMILAR: usize = 16;
/// Height of a lane.
const ROW_H: f32 = 56.0;
/// Where the beat candidates start, and where the sample side starts.
const BEAT_X: f32 = 152.0;
const SAMP_X: f32 = 736.0;
const BCELL: f32 = 42.0;

pub(crate) struct BeatCandidate {
    pub a: StepRow,
    pub b: StepRow,
    pub label: String,
}

pub(crate) struct Playground {
    pub backup: Project,
    /// Per lane: the original pattern, then variations, then patterns taken from presets.
    pub beats: [Vec<BeatCandidate>; NUM_SLOTS],
    pub beat_sel: [usize; NUM_SLOTS],
    /// Library index of each slot's sample when the playground was entered.
    pub originals: [Option<u32>; NUM_SLOTS],
    pub lists: [Vec<u32>; NUM_SLOTS],
    /// None = the original sample, Some(i) = `lists[i]`.
    pub sample_sel: [Option<usize>; NUM_SLOTS],
    pub live_filter: bool,
}

fn draw_pattern(p: &egui::Painter, c: Pos2, row: &[Step], col: Color32, selected: bool, hovered: bool) {
    // Each candidate is a little dial sunk into the plate.
    let radius = 13.0;
    p.circle_filled(c + vec2(0.0, 1.0), 20.5, PLATE_HI);
    p.circle_filled(c, 20.0, if selected { WELL_HI } else { WELL });
    if selected {
        p.circle_stroke(c, 18.5, stroke(1.6, Color32::WHITE));
    } else if hovered {
        p.circle_stroke(c, 18.5, stroke(1.0, TEXT_DIM));
    }
    for (i, st) in row.iter().enumerate() {
        let a = std::f32::consts::TAU * i as f32 / row.len() as f32 - std::f32::consts::FRAC_PI_2;
        let q = c + vec2(a.cos(), a.sin()) * radius;
        if st.is_on() {
            let v = st.vel as f32 / 127.0;
            let r = 1.6 + 1.6 * v;
            if st.chance < 100 {
                p.circle_stroke(q, r, stroke(1.0, col));
            } else {
                p.circle_filled(q, r, col);
            }
            if st.roll > 1 {
                p.circle_stroke(q, r + 1.6, stroke(0.8, alpha(col, 0.7)));
            }
        } else {
            p.circle_filled(q, 0.9, alpha(col, 0.28));
        }
    }
}

impl Gui {
    fn build_beat_candidates(&mut self, slot: usize, a: StepRow, b: StepRow) -> Vec<BeatCandidate> {
        let mut out = vec![BeatCandidate { a, b, label: "Your pattern".into() }];
        let sig = self.p.beat.sig;
        let len = sig.steps();
        let va = presets::variations(&a, sig, &mut self.rng);
        let vb = presets::variations(&b, sig, &mut self.rng);
        let names = ["Shifted", "Thinned", "Busier", "Euclidean", "Mirrored", "Repeat + roll", "Scattered", "Maybe"];
        let mut order: Vec<usize> = (0..va.len()).collect();
        self.rng.shuffle(&mut order);
        order.truncate(N_VARIATIONS);
        order.sort();
        for i in order {
            out.push(BeatCandidate { a: va[i], b: vb[i], label: format!("Variation: {}", names[i]) });
        }
        let mut pairs: Vec<(StepRow, StepRow, &str)> = presets::FACTORY
            .iter()
            .map(|f| {
                // The factory patterns are 4/4; other meters get them cut or repeated to fit.
                let ra = presets::fit_row(&presets::parse_row(f.a[slot]), len);
                let rb = presets::fit_row(&presets::parse_row(if f.b[slot].is_empty() { f.a[slot] } else { f.b[slot] }), len);
                (ra, rb, f.name)
            })
            .filter(|(ra, _, _)| ra.iter().any(|s| s.is_on()) && ra[..len] != a[..len])
            .collect();
        pairs.dedup_by(|x, y| x.0 == y.0);
        self.rng.shuffle(&mut pairs);
        for (ra, rb, name) in pairs.into_iter().take(N_FROM_PRESETS) {
            out.push(BeatCandidate { a: ra, b: rb, label: format!("From “{name}”") });
        }
        out
    }

    pub(crate) fn playground_enter(&mut self) {
        self.cancel_hot_swap();
        let backup = self.p.clone();
        let mut beats: [Vec<BeatCandidate>; NUM_SLOTS] = Default::default();
        for slot in 0..NUM_SLOTS {
            let lane = &backup.beat.lanes[slot];
            beats[slot] = self.build_beat_candidates(slot, lane.steps[0], lane.steps[1]);
        }
        let mut originals = [None; NUM_SLOTS];
        for slot in 0..NUM_SLOTS {
            originals[slot] = self.slot_lib_index(slot);
        }
        self.playground = Some(Playground {
            backup,
            beats,
            beat_sel: [0; NUM_SLOTS],
            originals,
            lists: Default::default(),
            sample_sel: [None; NUM_SLOTS],
            live_filter: false,
        });
        self.playground_rebuild_samples();
    }

    pub(crate) fn playground_cancel(&mut self) {
        if let Some(pg) = self.playground.take() {
            self.hot_swap = None;
            self.p = pg.backup;
            self.slot_sims = Default::default();
            self.dirty = true;
        }
    }

    /// Recomputes each lane's similar-sample list for the current filter.
    pub(crate) fn playground_rebuild_samples(&mut self) {
        let Some(pg) = self.playground.as_ref() else { return };
        let originals = pg.originals;
        let live = pg.live_filter;
        let mut lists: [Vec<u32>; NUM_SLOTS] = Default::default();
        for slot in 0..NUM_SLOTS {
            if let Some(o) = originals[slot] {
                lists[slot] = self.lib.nearest(o as usize, &self.visible, N_SIMILAR);
            }
        }
        if let Some(pg) = self.playground.as_mut() {
            for slot in 0..NUM_SLOTS {
                // Keep the selection pointing at the same sample where possible.
                let current = pg.sample_sel[slot].and_then(|i| pg.lists[slot].get(i).copied());
                pg.sample_sel[slot] = current.and_then(|c| lists[slot].iter().position(|&x| x == c));
            }
            pg.lists = lists;
        }
        if live {
            self.live_filter_apply();
        }
    }

    /// Live Filter: every unlocked lane jumps to the closest sample that passes the filter.
    pub(crate) fn live_filter_apply(&mut self) {
        let Some(pg) = self.playground.as_ref() else { return };
        let mut changes: Vec<(usize, usize, Option<usize>)> = Vec::new();
        for slot in 0..NUM_SLOTS {
            if self.p.slots[slot].lock {
                continue;
            }
            let Some(orig) = pg.originals[slot] else { continue };
            if self.mask.get(orig as usize).copied().unwrap_or(false) {
                changes.push((slot, orig as usize, None));
            } else if let Some(&first) = pg.lists[slot].first() {
                changes.push((slot, first as usize, Some(0)));
            }
        }
        for (slot, idx, sel) in changes {
            if self.slot_lib_index(slot) != Some(idx as u32) {
                self.load_into_slot(slot, idx);
            }
            if let Some(pg) = self.playground.as_mut() {
                pg.sample_sel[slot] = sel;
            }
        }
    }

    fn apply_beat(&mut self, slot: usize, cand: usize) {
        let Some(pg) = self.playground.as_mut() else { return };
        let Some(c) = pg.beats[slot].get(cand) else { return };
        self.p.beat.lanes[slot].steps = [c.a, c.b];
        pg.beat_sel[slot] = cand;
        self.dirty = true;
    }

    fn apply_sample(&mut self, slot: usize, sel: Option<usize>, audition: bool) {
        let Some(pg) = self.playground.as_mut() else { return };
        let idx = match sel {
            None => pg.originals[slot],
            Some(i) => pg.lists[slot].get(i).copied(),
        };
        let Some(idx) = idx else { return };
        pg.sample_sel[slot] = sel;
        self.load_into_slot(slot, idx as usize);
        if audition && !self.shared.engine.is_running() {
            self.pending_triggers.push(slot);
        }
    }

    pub(crate) fn combiner_view(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let top = rect.top() + 8.0;
        let samp_x = rect.left() + SAMP_X;
        let lower = Rect::from_min_max(pos2(rect.left(), top + NUM_SLOTS as f32 * ROW_H), rect.max);
        {
            let p = ui.painter();
            p.line_segment([pos2(samp_x - 1.0, rect.top() + 10.0), pos2(samp_x - 1.0, rect.bottom() - 10.0)], stroke(1.0, PLATE_LO));
            p.line_segment([pos2(samp_x, rect.top() + 10.0), pos2(samp_x, rect.bottom() - 10.0)], stroke(1.0, PLATE_HI));
        }

        let bx0 = rect.left() + BEAT_X;
        let main_x = samp_x + 36.0;
        let sim_x0 = samp_x + 76.0;
        let sim_w = (rect.right() - MARGIN - 44.0 - sim_x0) / N_SIMILAR as f32;

        for slot in 0..NUM_SLOTS {
            let y = top + slot as f32 * ROW_H;
            let cy = y + ROW_H * 0.5;
            let col = self.slot_color(slot);
            let locked = self.p.slots[slot].lock;

            // --- Lane label and lock ---
            let r = icon_button(ui, Rect::from_center_size(pos2(rect.left() + MARGIN + 12.0, cy), vec2(24.0, 24.0)), ("pg-block", slot), Icon::Lock, locked, ACCENT);
            if r.clicked() {
                self.p.slots[slot].lock = !locked;
                self.touch();
            }
            help(ui, &r, "Lock this lane so Random, Live Filter and the column pickers leave its pattern and sample alone.");
            {
                let flash = self.slot_flash(slot);
                let has = self.p.slots[slot].sample.is_some();
                let p = ui.painter();
                led(p, pos2(rect.left() + MARGIN + 36.0, cy), 3.0, col, if has { 0.3 + 0.7 * flash } else { 0.0 });
                let label = self.p.slots[slot].sample.as_ref().map(|s| s.category.short()).unwrap_or("EMPTY");
                p.text(pos2(rect.left() + MARGIN + 47.0, cy), Align2::LEFT_CENTER, format!("{}  {}", slot + 1, label), font(10.5), INK);
            }

            // --- Beat combiner row ---
            let n = self.playground.as_ref().map(|p| p.beats[slot].len()).unwrap_or(0);
            let mut pick = None;
            for k in 0..n {
                let gap = if k > 0 { 10.0 } else { 0.0 } + if k > N_VARIATIONS { 10.0 } else { 0.0 };
                let c = pos2(bx0 + BCELL * (k as f32 + 0.5) + gap, cy);
                let r = Rect::from_center_size(c, vec2(BCELL, BCELL + 8.0));
                let resp = ui.interact(r, ui.id().with(("pg-beat", slot, k)), Sense::click());
                let pg = self.playground.as_ref().unwrap();
                let cand = &pg.beats[slot][k];
                let shown = if self.p.beat.show == 1 { &cand.b } else { &cand.a };
                let sel = pg.beat_sel[slot] == k;
                draw_pattern(ui.painter(), c, &shown[..self.p.beat.steps()], if sel { col } else { dim(col, 0.75) }, sel, resp.hovered());
                if resp.clicked() {
                    pick = Some(k);
                }
                help(ui, &resp, &format!("{} — click to use this pattern for the lane.", cand.label));
            }
            if let Some(k) = pick {
                self.apply_beat(slot, k);
            }

            // --- Sample combiner row ---
            let (orig, sel, list) = {
                let pg = self.playground.as_ref().unwrap();
                (pg.originals[slot], pg.sample_sel[slot], pg.lists[slot].clone())
            };
            let mut pick: Option<Option<usize>> = None;
            // Main (original) sample.
            let c = pos2(main_x, cy);
            let resp = ui.interact(Rect::from_center_size(c, vec2(30.0, 30.0)), ui.id().with(("pg-main", slot)), Sense::click());
            {
                let p = ui.painter();
                let is_cur = sel.is_none() && orig.is_some() && self.slot_lib_index(slot) == orig;
                p.circle_filled(c + vec2(0.0, 1.0), 15.5, PLATE_HI);
                p.circle_filled(c, 15.0, WELL);
                p.circle_stroke(c, 10.0, stroke(1.2, if is_cur { Color32::WHITE } else { WELL_HI }));
                p.circle_filled(c, 5.0, if orig.is_some() { col } else { dim(col, 0.3) });
            }
            if resp.clicked() {
                pick = Some(None);
            }
            help(ui, &resp, "Main: the sample this lane had when you entered the playground.");
            let current = self.slot_lib_index(slot);
            well(
                ui.painter(),
                Rect::from_min_max(pos2(sim_x0 - 4.0, cy - 15.0), pos2(sim_x0 + sim_w * N_SIMILAR as f32 + 4.0, cy + 15.0)),
                15.0,
                WELL,
            );
            for k in 0..N_SIMILAR {
                let c = pos2(sim_x0 + sim_w * (k as f32 + 0.5), cy);
                let Some(&idx) = list.get(k) else {
                    ui.painter().circle_filled(c, 1.5, WELL_HI);
                    continue;
                };
                let resp = ui.interact(Rect::from_center_size(c, vec2(sim_w, 30.0)), ui.id().with(("pg-sim", slot, k)), Sense::click());
                let dc = cat_color(self.lib.samples[idx as usize].category);
                let p = ui.painter();
                if current == Some(idx) {
                    p.circle_stroke(c, 9.0, stroke(1.5, Color32::WHITE));
                }
                p.circle_filled(c, if resp.hovered() || current == Some(idx) { 5.0 } else { 3.4 }, dc);
                if resp.clicked() {
                    pick = Some(Some(k));
                }
                if resp.hovered() {
                    help(ui, &resp, &format!("{} — click to use it in this lane.", self.lib.samples[idx as usize].name));
                }
            }
            if let Some(sel) = pick {
                self.apply_sample(slot, sel, true);
            }
            let r = icon_button(ui, Rect::from_center_size(pos2(rect.right() - MARGIN - 16.0, cy), vec2(26.0, 26.0)), ("pg-refresh", slot), Icon::Refresh, false, ACCENT);
            if r.clicked() {
                // Re-anchor this lane's list on whatever is loaded now.
                let cur = self.slot_lib_index(slot);
                if let Some(pg) = self.playground.as_mut() {
                    pg.originals[slot] = cur;
                    pg.sample_sel[slot] = None;
                }
                self.playground_rebuild_samples();
            }
            help(ui, &r, "Refresh: make the current sample the new Main and list its neighbours.");
        }

        // --- Lower area ---
        let ly = lower.top() + 10.0;
        ui.painter().text(pos2(bx0, ly + 8.0), Align2::LEFT_CENTER, "BEAT COMBINER", font(10.5), INK);
        ui.painter().text(pos2(main_x - 15.0, ly + 8.0), Align2::LEFT_CENTER, "SAMPLE COMBINER", font(10.5), INK);
        let p = ui.painter();
        legend(p, pos2(bx0 + BCELL * 0.5, ly + 30.0), Align2::CENTER_CENTER, "CURRENT");
        legend(p, pos2(bx0 + BCELL * (1.0 + N_VARIATIONS as f32 * 0.5) + 10.0, ly + 30.0), Align2::CENTER_CENTER, "BEAT VARIATIONS");
        legend(
            p,
            pos2(bx0 + BCELL * (1.0 + N_VARIATIONS as f32 + N_FROM_PRESETS as f32 * 0.5) + 20.0, ly + 30.0),
            Align2::CENTER_CENTER,
            "EXTRACTED FROM PRESETS",
        );
        legend(p, pos2(main_x, ly + 30.0), Align2::CENTER_CENTER, "MAIN");
        legend(p, pos2(sim_x0 + sim_w * N_SIMILAR as f32 * 0.5, ly + 30.0), Align2::CENTER_CENTER, "SIMILAR SAMPLES, NEAREST FIRST");

        // Column pickers.
        let max_beats = self.playground.as_ref().map(|p| p.beats.iter().map(|b| b.len()).max().unwrap_or(0)).unwrap_or(0);
        for k in 0..max_beats {
            let gap = if k > 0 { 10.0 } else { 0.0 } + if k > N_VARIATIONS { 10.0 } else { 0.0 };
            let c = pos2(bx0 + BCELL * (k as f32 + 0.5) + gap, ly + 52.0);
            let r = icon_button(ui, Rect::from_center_size(c, vec2(22.0, 18.0)), ("pg-bcol", k), Icon::Up, false, ACCENT);
            if r.clicked() {
                for slot in 0..NUM_SLOTS {
                    if !self.p.slots[slot].lock {
                        self.apply_beat(slot, k);
                    }
                }
            }
            help(ui, &r, "Use this whole column: every unlocked lane takes the pattern above.");
        }
        for k in 0..=N_SIMILAR {
            let c = if k == 0 { pos2(main_x, ly + 52.0) } else { pos2(sim_x0 + sim_w * (k as f32 - 0.5), ly + 52.0) };
            let r = icon_button(ui, Rect::from_center_size(c, vec2(22.0, 18.0)), ("pg-scol", k), Icon::Up, false, ACCENT);
            if r.clicked() {
                for slot in 0..NUM_SLOTS {
                    if !self.p.slots[slot].lock {
                        self.apply_sample(slot, if k == 0 { None } else { Some(k - 1) }, false);
                    }
                }
            }
            help(ui, &r, "Use this whole column: every unlocked lane takes the sample above.");
        }

        // Beat actions.
        let by = ly + 86.0;
        let b = Rect::from_min_size(pos2(bx0, by), vec2(130.0, 30.0));
        let r = button(ui, b, "pg-brand", "Random beat", false, WARN);
        if r.clicked() {
            for slot in 0..NUM_SLOTS {
                if !self.p.slots[slot].lock {
                    let n = self.playground.as_ref().map(|p| p.beats[slot].len()).unwrap_or(0);
                    if n > 0 {
                        let k = self.rng.usize(0..n);
                        self.apply_beat(slot, k);
                    }
                }
            }
        }
        help(ui, &r, "Random: every unlocked lane picks one of its candidate patterns.");
        let b = Rect::from_min_size(pos2(bx0 + 138.0, by), vec2(150.0, 30.0));
        let r = button(ui, b, "pg-breroll", "New candidates", false, ACCENT);
        if r.clicked() {
            for slot in 0..NUM_SLOTS {
                let (a, bb) = {
                    let pg = self.playground.as_ref().unwrap();
                    (pg.beats[slot][0].a, pg.beats[slot][0].b)
                };
                let cands = self.build_beat_candidates(slot, a, bb);
                if let Some(pg) = self.playground.as_mut() {
                    let keep = pg.beat_sel[slot] == 0;
                    pg.beats[slot] = cands;
                    if !keep {
                        pg.beat_sel[slot] = usize::MAX;
                    }
                }
            }
        }
        help(ui, &r, "Deal a fresh set of variations and preset patterns for every lane.");

        // Sample actions.
        let live = self.playground.as_ref().map(|p| p.live_filter).unwrap_or(false);
        let b = Rect::from_min_size(pos2(main_x - 15.0, by), vec2(120.0, 30.0));
        let r = button(ui, b, "pg-live", "Live Filter", live, GOOD);
        if r.clicked() {
            if let Some(pg) = self.playground.as_mut() {
                pg.live_filter = !live;
            }
            if !live {
                self.filter_open = true;
                self.live_filter_apply();
            }
        }
        help(ui, &r, "Live Filter: while on, every change in Search & Filter forces the whole kit to the closest matching sounds.");
        let b = Rect::from_min_size(pos2(main_x + 113.0, by), vec2(160.0, 30.0));
        let r = button(ui, b, "pg-srand", "Random samples", false, WARN);
        if r.clicked() {
            self.random_kit(false);
            if let Some(pg) = self.playground.as_mut() {
                pg.sample_sel = [None; NUM_SLOTS];
            }
            for slot in 0..NUM_SLOTS {
                if !self.p.slots[slot].lock {
                    let cur = self.slot_lib_index(slot);
                    if let Some(pg) = self.playground.as_mut() {
                        pg.originals[slot] = cur;
                    }
                }
            }
            self.playground_rebuild_samples();
        }
        help(ui, &r, "Random: every unlocked lane gets a random sample of its type from the filtered set.");

        // Cancel / OK.
        let b = Rect::from_min_size(pos2(rect.right() - MARGIN - 210.0, by), vec2(100.0, 30.0));
        let r = button(ui, b, "pg-cancel", "Cancel", false, BAD);
        ui.painter().rect_stroke(b, 4.0, stroke(1.5, BAD), StrokeKind::Inside);
        if r.clicked() {
            self.playground_cancel();
        }
        help(ui, &r, "Leave the playground and restore the exact kit and beat you had when you entered (Esc).");
        let b = Rect::from_min_size(pos2(rect.right() - MARGIN - 100.0, by), vec2(100.0, 30.0));
        let r = button(ui, b, "pg-ok", "Keep", true, GOOD);
        if r.clicked() {
            self.playground = None;
        }
        help(ui, &r, "Keep the current kit and beat and leave the playground (Enter).");
    }
}
