//! Settings tab.

use crate::ui::theme::*;
use crate::ui::widgets::*;
use crate::ui::{App, UiExit};
use crate::state::Job;
use egui::{RichText, Ui};
use super::{centered, setting};

impl App {
    pub(super) fn settings_tab(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.add_space(20.0);
        centered(ui, 760.0, |ui| {
            panel(ui, "App", |ui| {
                if setting(ui, "Start with Windows", "Starts hidden in the tray when you sign in.", &mut self.autostart) {
                    let _ = crate::config::set_autostart(self.autostart);
                    crate::tray::set_autostart_check(self.autostart);
                }
                if setting(ui, "Close button hides to tray", "Quit from the tray menu. Off = closing quits.", &mut self.cfg.close_to_tray) {
                    self.cfg.save();
                }
                if setting(ui, "Low-battery notification", "Windows notification at the mouse's warning level.", &mut self.cfg.low_battery_toast) {
                    self.cfg.save();
                }
                ui.add_space(4.0);
                ui.label("Also notify at (opt in):");
                ui.horizontal_wrapped(|ui| {
                    for l in [75u8, 50, 30, 20, 10, 5] {
                        let mut on = self.cfg.battery_levels.contains(&l);
                        if ui.checkbox(&mut on, format!("{l}%")).changed() {
                            self.cfg.battery_levels.retain(|&x| x != l);
                            if on {
                                self.cfg.battery_levels.push(l);
                            }
                            self.cfg.save();
                        }
                    }
                });
                if setting(ui, "Install updates automatically", "Checks GitHub at start and every 12 hours. Tray menu > Check for updates checks now.", &mut self.cfg.auto_update) {
                    self.cfg.save();
                }
                if setting(ui, "Fully charged notification", "Windows notification when the mouse reaches 100% on the charger.", &mut self.cfg.full_charge_toast) {
                    self.cfg.save();
                }
                ui.add_space(4.0);
                hint(ui, "Tray: one click opens quick controls, double-click opens this window.");
            });
            ui.add_space(12.0);
            panel(ui, "Devices", |ui| {
                let s = &self.snap;
                match &s.kb {
                    Some(k) => ui.label(RichText::new(format!("Huntsman V2 Analog · firmware {} · onboard profile {}", k.fw, k.profile)).color(TXT)),
                    None => ui.label(RichText::new("Huntsman V2 Analog · not connected").color(DIM)),
                };
                match &s.mouse {
                    Some(m) => ui.label(RichText::new(format!("Viper V3 Pro · firmware {} · {}%", m.fw, m.battery)).color(TXT)),
                    None => ui.label(RichText::new("Viper V3 Pro · not connected").color(DIM)),
                };
                if s.demo {
                    ui.label(RichText::new("Demo mode: fake devices, nothing is written.").color(WARN));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if secondary(ui, "Reload devices", !s.busy).clicked() {
                        self.send(Job::Refresh);
                    }
                    if secondary(ui, "Quit RazerLite", true).clicked() {
                        self.close(ctx, UiExit::Quit);
                    }
                });
            });
            ui.add_space(12.0);
            ui.label(RichText::new(format!("RazerLite {} · settings are stored on the devices, not in the cloud", env!("CARGO_PKG_VERSION"))).color(DIM).size(12.0));
        });
    }
}
