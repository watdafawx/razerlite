//! Macros tab: key recorder and macro editor.

use crate::ui::theme::*;
use crate::ui::widgets::*;
use crate::config::{Macro, MacroStep};
use crate::ui::App;
use egui::{Align, Color32, Layout, Rect, RichText, Sense, Stroke, Ui, vec2};
use super::{centered, list_row};

impl App {
    pub(super) fn macros_tab(&mut self, ui: &mut Ui) {
        // recording: capture key events
        if let Some(_start) = self.recording {
            let evs: Vec<(egui::Key, bool)> = ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed, repeat: false, .. } = e { Some((*key, *pressed)) } else { None }).collect());
            if !evs.is_empty() {
                if let Some(m) = self.cfg.macros.get_mut(self.macro_sel) {
                    for (k, down) in evs {
                        let now = std::time::Instant::now();
                        if let Some(last) = self.rec_last {
                            let ms = now.duration_since(last).as_millis() as u32;
                            if ms > 0 {
                                m.steps.push(MacroStep::Delay(ms));
                            }
                        }
                        self.rec_last = Some(now);
                        let name = k.name().to_string();
                        m.steps.push(if down { MacroStep::Down(name) } else { MacroStep::Up(name) });
                    }
                }
            }
            ui.ctx().request_repaint();
        }
        ui.add_space(16.0);
        let mut save = false;
        let mut delete = false;
        centered(ui, 1000.0, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(270.0);
                    panel(ui, "Macros", |ui| {
                    for (i, m) in self.cfg.macros.iter().enumerate() {
                        let n = m.steps.iter().filter(|s| matches!(s, MacroStep::Down(_))).count();
                        if list_row(ui, &m.name, &format!("{n} keys"), self.macro_sel == i).clicked() {
                            self.macro_sel = i;
                            self.recording = None;
                        }
                    }
                    if self.cfg.macros.is_empty() {
                        hint(ui, "No macros yet.");
                    }
                    ui.add_space(6.0);
                    if secondary(ui, "+ New macro", true).clicked() {
                        let n = self.cfg.macros.len() + 1;
                        self.cfg.macros.push(Macro { name: format!("Macro {n}"), steps: Vec::new(), delay_mode: 0 });
                        self.macro_sel = self.cfg.macros.len() - 1;
                        self.cfg.save();
                    }
                    });
                });
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    self.macro_editor(ui, &mut save, &mut delete);
                });
            });
        });
        let sel = self.macro_sel;
        if delete && sel < self.cfg.macros.len() {
            self.cfg.macros.remove(sel);
            self.macro_sel = 0;
            self.recording = None;
            save = true;
        }
        if save {
            self.cfg.save();
        }
    }

    fn macro_editor(&mut self, ui: &mut Ui, save: &mut bool, delete: &mut bool) {
        let sel = self.macro_sel;
        if self.cfg.macros.get(sel).is_none() {
            panel(ui, "Editor", |ui| hint(ui, "Create a macro on the left, then record it."));
            return;
        }
        panel(ui, "Editor", |ui| {
                let recording = self.recording.is_some();
                ui.horizontal(|ui| {
                    let m = &mut self.cfg.macros[sel];
                    ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(220.0));
                    let (r, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
                    ui.painter().circle(r.center(), 16.0, RAISED, Stroke::new(2.0, BAD));
                    if recording {
                        ui.painter().rect_filled(Rect::from_center_size(r.center(), vec2(11.0, 11.0)), 2, BAD);
                    } else {
                        ui.painter().circle_filled(r.center(), 6.0, BAD);
                    }
                    if resp.on_hover_text("Record keys").clicked() {
                        if recording {
                            self.recording = None;
                            *save = true;
                        } else {
                            m.steps.clear();
                            self.recording = Some(std::time::Instant::now());
                            self.rec_last = None;
                        }
                    }
                    ui.label(RichText::new(if recording { "Recording… press keys, click ■ to stop" } else { "Record" }).color(if recording { BAD } else { TXT }));
                });
                ui.horizontal(|ui| {
                    let m = &mut self.cfg.macros[sel];
                    ui.label(RichText::new("Delays").color(MUT));
                    if let Some(i) = seg(ui, &["Recorded", "Fixed 20 ms", "None"], Some(m.delay_mode as usize), false) {
                        m.delay_mode = i as u8;
                        *save = true;
                    }
                });
                ui.add_space(8.0);
                let m = &mut self.cfg.macros[sel];
                let mut remove = None;
                egui::Frame::new().fill(Color32::from_rgb(0x12, 0x13, 0x15)).stroke(Stroke::new(1.0, BD)).corner_radius(6).inner_margin(8).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().max_height(320.0).min_scrolled_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                        if m.steps.is_empty() {
                            hint(ui, "Empty. Click record and press some keys.");
                        }
                        for (i, s) in m.steps.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.add_sized(vec2(30.0, 18.0), egui::Label::new(RichText::new(format!("{}", i + 1)).color(DIM).size(12.0)));
                                match s {
                                    MacroStep::Down(k) => {
                                        ui.label(RichText::new("↓").color(ACC2));
                                        ui.label(RichText::new(k).color(FG));
                                    }
                                    MacroStep::Up(k) => {
                                        ui.label(RichText::new("↑").color(INFO));
                                        ui.label(RichText::new(k).color(FG));
                                    }
                                    MacroStep::Delay(ms) => {
                                        ui.label(RichText::new("⏱").color(DIM));
                                        ui.label(RichText::new(format!("{ms} ms")).color(MUT).italics());
                                    }
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("✕").clicked() {
                                        remove = Some(i);
                                    }
                                });
                            });
                        }
                    });
                });
                if let Some(i) = remove {
                    m.steps.remove(i);
                    *save = true;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if secondary(ui, "Insert 50 ms delay", true).clicked() {
                        m.steps.push(MacroStep::Delay(50));
                        *save = true;
                    }
                    if secondary(ui, "Delete macro", true).clicked() {
                        *delete = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        primary(ui, "Save to keyboard", false).on_disabled_hover_text("Needs Synapse's macro-memory commands decoded and a test with Synapse removed. Coming next.");
                    });
                });
                ui.add_space(4.0);
                ui.label(RichText::new("Macros are saved in RazerLite for now. Writing them to the keyboard's memory (so they work without the app) is the next protocol step.").color(DIM).size(12.0));
        });
    }
}
