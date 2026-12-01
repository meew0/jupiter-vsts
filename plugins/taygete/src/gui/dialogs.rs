//! Floating windows: sample folders, preset browser, save preset.

use nih_plug_egui::egui::{self, pos2, vec2, Sense};

use super::widgets::*;
use super::Gui;
use crate::library;
use crate::presets;

impl Gui {
    pub(crate) fn folders_window(&mut self, ctx: &egui::Context) {
        if !self.folders_open {
            return;
        }
        let h = library::global();
        let mut open = true;
        egui::Window::new("Sample Folders")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(pos2(480.0, 150.0))
            .show(ctx, |ui| {
                ui.set_width(560.0);
                ui.label(
                    egui::RichText::new(
                        "Taygete listens to every one-shot in these folders once, then remembers them. \
                         Files longer than 12 seconds are treated as loops and left out.",
                    )
                    .size(13.0)
                    .color(INK_DIM),
                );
                ui.add_space(6.0);
                let roots = h.config.lock().roots.clone();
                let lib = self.lib.clone();
                let mut per_root = vec![0usize; lib.roots.len()];
                for s in &lib.samples {
                    if let Some(c) = per_root.get_mut(s.root as usize) {
                        *c += 1;
                    }
                }
                let mut remove = None;
                egui::Grid::new("folders-grid").num_columns(3).striped(true).spacing(vec2(14.0, 6.0)).show(ui, |ui| {
                    ui.label(egui::RichText::new("Folder").size(12.5).color(INK_DIM));
                    ui.label(egui::RichText::new("Samples").size(12.5).color(INK_DIM));
                    ui.label("");
                    ui.end_row();
                    for (i, root) in roots.iter().enumerate() {
                        ui.label(egui::RichText::new(root).size(13.5));
                        let n = lib.roots.iter().position(|r| r == root).map(|ri| per_root[ri]);
                        ui.label(egui::RichText::new(n.map(|n| n.to_string()).unwrap_or_else(|| "not scanned".into())).size(13.5).color(INK_DIM));
                        if ui.small_button("Remove").clicked() {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
                if roots.is_empty() {
                    ui.label(egui::RichText::new("No folders yet.").size(13.5).color(INK_DIM));
                }
                if let Some(i) = remove {
                    h.config.lock().roots.remove(i);
                    h.save_config();
                    h.start_scan(false);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Add folder…").clicked() {
                        let tx = self.folder_tx.clone();
                        std::thread::spawn(move || {
                            if let Some(dir) = rfd::FileDialog::new().set_title("Add sample folder").pick_folder() {
                                let _ = tx.send(dir.to_string_lossy().to_string());
                            }
                        });
                    }
                    ui.label(egui::RichText::new("or paste a path:").size(13.0).color(INK_DIM));
                    let resp = ui.add(egui::TextEdit::singleline(&mut self.folder_input).desired_width(260.0).hint_text("/path/to/samples"));
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.button("Add").clicked() || enter) && !self.folder_input.trim().is_empty() {
                        let path = std::mem::take(&mut self.folder_input);
                        self.add_folder(&path);
                    }
                });
                ui.add_space(8.0);
                ui.separator();
                let scanning = h.is_scanning();
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!scanning, |ui| {
                        if ui.button("Scan & Refresh").on_hover_text("Look for new, changed and removed files.").clicked() {
                            h.start_scan(false);
                        }
                        if ui.button("Force rescan").on_hover_text("Analyse every file again from scratch.").clicked() {
                            h.start_scan(true);
                        }
                    });
                    let s = h.scan_status();
                    if scanning {
                        let frac = if s.total > 0 { s.done as f32 / s.total as f32 } else { 0.0 };
                        ui.add(egui::ProgressBar::new(frac).desired_width(220.0).text(format!("{} {}/{}", s.phase, s.done, s.total)));
                    } else if !s.message.is_empty() {
                        ui.label(egui::RichText::new(s.message).size(13.0).color(GOOD));
                    }
                });
            });
        if !open {
            self.folders_open = false;
        }
    }

    pub(crate) fn presets_window(&mut self, ctx: &egui::Context) {
        if !self.presets_open {
            return;
        }
        let mut open = true;
        let mut load_factory = None;
        let mut load_user = None;
        let mut delete_user = None;
        egui::Window::new("Presets")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(pos2(660.0, 110.0))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.preset_search).hint_text("Search presets…").desired_width(200.0));
                    let (r, _) = ui.allocate_exact_size(vec2(26.0, 22.0), Sense::hover());
                    let resp = icon_button(ui, r, "preset-dice", Icon::Dice, false, ACCENT);
                    if resp.clicked() {
                        load_factory = Some(self.rng.usize(0..presets::FACTORY.len()));
                    }
                    resp.on_hover_text("Load a random factory beat");
                    ui.checkbox(&mut self.preset_keep_kit, "Keep my kit").on_hover_text(
                        "When loading one of your presets, take only its beat and keep the current samples.",
                    );
                });
                ui.add_space(4.0);
                let q = self.preset_search.to_lowercase();
                egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                    ui.label(egui::RichText::new("YOUR PRESETS").size(12.0).color(INK_DIM));
                    let users: Vec<String> = self.user_presets.iter().filter(|n| n.to_lowercase().contains(&q)).cloned().collect();
                    if users.is_empty() {
                        ui.label(egui::RichText::new("Nothing saved yet — use Save in the header.").size(13.0).color(INK_DIM));
                    }
                    for name in users {
                        ui.horizontal(|ui| {
                            if ui.add(egui::Button::new(egui::RichText::new(&name).size(14.0)).min_size(vec2(330.0, 22.0))).clicked() {
                                load_user = Some(name.clone());
                            }
                            if ui.small_button("Delete").clicked() {
                                delete_user = Some(name.clone());
                            }
                        });
                    }
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("FACTORY BEATS").size(12.0).color(INK_DIM));
                    for (i, f) in presets::FACTORY.iter().enumerate() {
                        if !f.name.to_lowercase().contains(&q) {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            let sel = self.factory_idx == Some(i);
                            let text = egui::RichText::new(f.name).size(12.0).color(if sel { ACCENT } else { INK });
                            if ui.add(egui::Button::new(text).min_size(vec2(330.0, 22.0))).clicked() {
                                load_factory = Some(i);
                            }
                            ui.label(egui::RichText::new(format!("{:.0} bpm", f.tempo)).size(12.5).color(INK_DIM));
                        });
                    }
                });
            });
        if let Some(i) = load_factory {
            self.load_factory(i);
        }
        if let Some(name) = load_user {
            if let Some(mut proj) = presets::load_user_preset(&name) {
                proj.sanitize();
                // What plays the kit belongs to this instance, not to the preset.
                proj.midi_only = self.p.midi_only;
                if self.preset_keep_kit {
                    proj.slots = self.p.slots.clone();
                }
                self.p = proj;
                self.factory_idx = None;
                self.slot_sims = Default::default();
                self.playground = None;
                self.hot_swap = None;
                self.dirty = true;
                self.set_status(format!("Loaded “{name}”"));
            } else {
                self.set_status(format!("Could not read preset “{name}”"));
            }
        }
        if let Some(name) = delete_user {
            presets::delete_user_preset(&name);
            self.user_presets = presets::list_user_presets();
        }
        if !open {
            self.presets_open = false;
        }
    }

    pub(crate) fn save_window(&mut self, ctx: &egui::Context) {
        if !self.save_open {
            return;
        }
        let mut open = true;
        let mut save = false;
        egui::Window::new("Save Preset")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(pos2(600.0, 220.0))
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let before = self.p.name.clone();
                    let resp = ui.add(egui::TextEdit::singleline(&mut self.p.name).desired_width(230.0));
                    if self.p.name != before {
                        self.dirty = true;
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        save = true;
                    }
                    let (r, _) = ui.allocate_exact_size(vec2(26.0, 22.0), Sense::hover());
                    let resp = icon_button(ui, r, "name-dice", Icon::Dice, false, ACCENT);
                    if resp.clicked() {
                        self.p.name = presets::random_name(&mut self.rng);
                        self.dirty = true;
                    }
                    resp.on_hover_text("Suggest a name");
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        save = true;
                    }
                    ui.label(egui::RichText::new("Saves the kit, sound settings and both patterns.").size(12.5).color(INK_DIM));
                });
            });
        if save {
            match presets::save_user_preset(&self.p) {
                Ok(name) => {
                    self.set_status(format!("Saved preset “{name}”"));
                    self.user_presets = presets::list_user_presets();
                    self.save_open = false;
                    self.dirty = true;
                }
                Err(e) => self.set_status(format!("Could not save: {e}")),
            }
        }
        if !open {
            self.save_open = false;
        }
    }
}
