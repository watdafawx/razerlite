//! Mouse tab > Performance: per-game DPI stage and polling rate.

use super::centered;
use crate::games::{self, GameProfile};
use crate::state::MouseState;
use crate::ui::App;
use crate::ui::theme::*;
use crate::ui::widgets::*;
use egui::{Align, Layout, RichText, Ui, vec2};

#[derive(Default)]
pub struct GamesUi {
    /// Running programs, listed while the picker is open
    apps: Option<Vec<(String, String)>>,
    typed: String,
}

const RATES: [u16; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

impl App {
    pub(super) fn game_profiles(&mut self, ui: &mut Ui, m: &MouseState) {
        centered(ui, 1000.0, |ui| {
            panel(ui, "Game profiles", |ui| {
                hint(ui, "Switches the mouse while a program is in front and back again afterwards. Needs the tray app running.");
                ui.add_space(6.0);
                let mut changed = false;
                let mut remove = None;
                for (i, g) in self.cfg.games.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        changed |= switch(ui, &mut g.on).changed();
                        ui.allocate_ui_with_layout(vec2(210.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_min_width(210.0);
                            ui.add(egui::Label::new(RichText::new(&g.exe).color(if g.on { FG } else { DIM })).truncate());
                        });
                        let n = m.stages.stages.len();
                        let label = match g.stage {
                            None => "Keep DPI".to_string(),
                            Some(s) => match m.stages.stages.get((s as usize).wrapping_sub(1)) {
                                Some(v) => format!("Stage {s} ({})", v.0),
                                None => format!("Stage {s} (missing)"),
                            },
                        };
                        egui::ComboBox::from_id_salt(("game_dpi", i)).width(150.0).selected_text(label).show_ui(ui, |ui| {
                            changed |= ui.selectable_value(&mut g.stage, None, "Keep DPI").changed();
                            for s in 1..=n {
                                changed |= ui.selectable_value(&mut g.stage, Some(s as u8), format!("Stage {s} ({})", m.stages.stages[s - 1].0)).changed();
                            }
                        });
                        let hz = |v: Option<u16>| v.map(|h| format!("{h} Hz")).unwrap_or("Keep polling rate".into());
                        egui::ComboBox::from_id_salt(("game_hz", i)).width(150.0).height(330.0).selected_text(hz(g.polling)).show_ui(ui, |ui| {
                            for v in std::iter::once(None).chain(RATES.map(Some)) {
                                changed |= ui.selectable_value(&mut g.polling, v, hz(v)).changed();
                            }
                        });
                        if g.stage.is_none() && g.polling.is_none() {
                            ui.label(RichText::new("changes nothing yet").color(WARN).size(12.0));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Remove").clicked() {
                                remove = Some(i);
                            }
                        });
                    });
                }
                if let Some(i) = remove {
                    self.cfg.games.remove(i);
                    changed = true;
                }
                if self.cfg.games.is_empty() {
                    hint(ui, "None yet.");
                }
                ui.add_space(6.0);

                let mut add = None;
                ui.horizontal(|ui| {
                    let open = self.games_ui.apps.is_some();
                    if secondary(ui, if open { "Close list" } else { "Pick a running program" }, true).clicked() {
                        self.games_ui.apps = if open { None } else { Some(games::running_apps()) };
                    }
                    ui.label(RichText::new("or").color(MUT));
                    let e = ui.add(egui::TextEdit::singleline(&mut self.games_ui.typed).hint_text("game.exe").desired_width(200.0));
                    let enter = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let name = games::clean_exe(&self.games_ui.typed);
                    if (secondary(ui, "Add", name.is_some()).clicked() || enter) && name.is_some() {
                        add = name;
                        self.games_ui.typed.clear();
                    }
                });
                if let Some(apps) = &self.games_ui.apps {
                    if apps.is_empty() {
                        hint(ui, "No programs with a window. Start the game first, or type its .exe name.");
                    }
                    egui::ScrollArea::vertical().id_salt("apps").max_height(220.0).min_scrolled_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                        for (exe, title) in apps {
                            let t: String = title.chars().take(60).collect();
                            if super::list_row(ui, exe, &t, false).clicked() {
                                add = Some(exe.clone());
                            }
                        }
                    });
                }
                if let Some(exe) = add {
                    self.games_ui.apps = None;
                    if !self.cfg.games.iter().any(|g| g.exe.eq_ignore_ascii_case(&exe)) {
                        self.cfg.games.push(GameProfile { exe, on: true, stage: None, polling: None });
                        changed = true;
                    }
                }
                if changed {
                    self.cfg.save();
                }
                hint(ui, "The DPI change is temporary and your saved stages stay as they are. The polling rate is written only when it differs. 2000 Hz and up need the wireless dongle.");
            });
        });
    }
}
