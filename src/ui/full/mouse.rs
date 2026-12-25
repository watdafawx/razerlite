//! Mouse tab: performance and power panels.

use super::{empty, two_panels};
use crate::state::{Job, UNREAD_LOW_BATT, UNREAD_SLEEP};
use crate::ui::theme::*;
use crate::ui::widgets::*;
use crate::ui::{App, Sub};
use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

impl App {
    pub(super) fn mouse_tab(&mut self, ui: &mut Ui) {
        let Some(m) = self.snap.mouse.clone() else {
            empty(ui, "Viper V3 Pro not found", "Plug in the dongle or cable, then open this tab again.");
            return;
        };
        let (stage, _) = ui.allocate_exact_size(vec2(ui.available_width(), 300.0), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(stage, 0, Color32::from_rgb(0x1b, 0x1c, 0x1e));
        let mr = self.paint_mouse(&p, Rect::from_center_size(stage.center() - vec2(0.0, 8.0), vec2(170.0, 250.0)), m.battery, battery_color(m.battery, m.low_batt, m.charging));
        if self.mouse_sub == Sub::Customize {
            self.mouse_callouts(ui, stage, mr, &m);
            ui.add_space(16.0);
            self.mouse_customize(ui, &m);
            return;
        }
        let labels_l = [("Left click", 0.22), ("Side forward", 0.47), ("Side back", 0.6)];
        let labels_r = [("Right click", 0.22), ("Wheel", 0.17), ("DPI (bottom)", 0.85)];
        for (t, f) in labels_l {
            let y = mr.min.y + mr.height() * f;
            p.line_segment([pos2(mr.min.x - 70.0, y), pos2(mr.min.x + 18.0, y)], Stroke::new(1.0, Color32::from_rgb(0x55, 0x58, 0x5e)));
            p.text(pos2(mr.min.x - 78.0, y), Align2::RIGHT_CENTER, t, font(12.0), TXT);
        }
        for (i, (t, f)) in labels_r.iter().enumerate() {
            let y = mr.min.y + mr.height() * f + if i == 1 { -14.0 } else { 0.0 };
            p.line_segment([pos2(mr.max.x - 18.0 - if i == 1 { 52.0 } else { 0.0 }, y), pos2(mr.max.x + 70.0, y)], Stroke::new(1.0, Color32::from_rgb(0x55, 0x58, 0x5e)));
            p.text(pos2(mr.max.x + 78.0, y), Align2::LEFT_CENTER, *t, font(12.0), TXT);
        }
        p.text(pos2(stage.center().x, stage.max.y - 16.0), Align2::CENTER_CENTER, format!("{}%{}  ·  firmware {}", m.battery, if m.charging { " charging" } else { "" }, m.fw), font(12.0), MUT);
        ui.add_space(16.0);

        match self.mouse_sub {
            Sub::Power => self.mouse_power(ui, &m),
            _ => self.mouse_perf(ui, &m),
        }
    }

    fn mouse_perf(&mut self, ui: &mut Ui, m: &crate::state::MouseState) {
        let mut st = self.stages_dirty.clone().unwrap_or_else(|| m.stages.clone());
        let mut changed = false;
        two_panels(ui, |ui, ui2| {
            {
                panel(ui, "Sensitivity", |ui| {
                    hint(ui, "The DPI button cycles these. Click a stage to edit, double-click to make it active.");
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let colors = [BAD, WARN, ACC, INFO, Color32::from_rgb(0xa8, 0x55, 0xf7)];
                        for i in 0..st.stages.len() {
                            let (r, resp) = ui.allocate_exact_size(vec2(84.0, 64.0), Sense::click());
                            let active = st.active as usize == i + 1;
                            let editing = self.stage_edit == i;
                            ui.painter().rect(
                                r,
                                8,
                                if active { alpha(ACC, 28) } else { SURF },
                                Stroke::new(if editing { 2.0 } else { 1.0 }, if active || editing { ACC } else { BD }),
                                StrokeKind::Inside,
                            );
                            ui.painter().text(r.min + vec2(10.0, 8.0), Align2::LEFT_TOP, format!("Stage {}", i + 1), font(11.0), DIM);
                            ui.painter().text(r.min + vec2(10.0, 26.0), Align2::LEFT_TOP, st.stages[i].0.to_string(), font_sb(19.0), FG);
                            ui.painter().circle_filled(pos2(r.max.x - 12.0, r.min.y + 12.0), 4.5, colors[i % 5]);
                            if resp.clicked() {
                                self.stage_edit = i;
                            }
                            if resp.double_clicked() {
                                st.active = i as u8 + 1;
                                changed = true;
                            }
                        }
                        if st.stages.len() < 5
                            && ui.add_sized(vec2(44.0, 64.0), egui::Button::new(RichText::new("+").size(20.0).color(DIM)).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, BD))).clicked()
                        {
                            let v = (st.stages.last().map(|s| s.0).unwrap_or(800) * 2).min(35000);
                            st.stages.push((v, v));
                            self.stage_edit = st.stages.len() - 1;
                            changed = true;
                        }
                    });
                    ui.add_space(6.0);
                    let i = self.stage_edit.min(st.stages.len().saturating_sub(1));
                    if i < st.stages.len() {
                        let mut v = st.stages[i].0;
                        let r = slider_row(ui, &format!("Stage {}", i + 1), &mut v, 100..=6400, " DPI");
                        if r.changed() {
                            st.stages[i] = (v / 50 * 50, v / 50 * 50);
                            changed = true;
                        }
                        let mut remove_stage = false;
                        ui.horizontal(|ui| {
                            ui.add_space(138.0);
                            let mut exact = st.stages[i].0;
                            if ui.add(egui::DragValue::new(&mut exact).range(100..=35000).speed(10).suffix(" DPI")).changed() {
                                st.stages[i] = (exact, exact);
                                changed = true;
                            }
                            if st.stages.len() > 1 && ui.button("Remove stage").clicked() {
                                remove_stage = true;
                            }
                        });
                        if remove_stage {
                            st.stages.remove(i);
                            st.active = st.active.min(st.stages.len() as u8).max(1);
                            self.stage_edit = 0;
                            changed = true;
                        }
                    }
                    ui.add_space(6.0);
                    let dirty = self.stages_dirty.is_some() || changed;
                    ui.horizontal(|ui| {
                        if primary(ui, "Save DPI", dirty).clicked() {
                            self.send(Job::MouseStages(st.clone()));
                            self.stages_dirty = None;
                            changed = false;
                        }
                        if dirty && secondary(ui, "Undo", true).clicked() {
                            self.stages_dirty = None;
                            changed = false;
                            st = m.stages.clone();
                        }
                    });
                });
            }
            {
                let ui = ui2;
                panel(ui, "Polling rate", |ui| {
                    hint(ui, if m.wired { "Up to 1000 Hz over the cable." } else { "4000 / 8000 Hz need the HyperPolling dongle and use more battery." });
                    let rates: Vec<u16> = crate::device::mouse_rates(m.wired).iter().rev().map(|r| r.0).collect();
                    let names: Vec<String> = rates.iter().map(|r| r.to_string()).collect();
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    if let Some(i) = seg(ui, &names, rates.iter().position(|&r| r == m.polling), true) {
                        self.send(Job::MousePolling(rates[i]));
                    }
                    ui.label(RichText::new("Hz").color(DIM).size(12.0));
                });
            }
        });
        if changed {
            self.stages_dirty = Some(st);
        }
        ui.add_space(14.0);
        self.game_profiles(ui, m);
    }

    fn mouse_power(&mut self, ui: &mut Ui, m: &crate::state::MouseState) {
        two_panels(ui, |ui, ui2| {
            {
                panel(ui, "Battery", |ui| {
                    ui.label(sb(format!("{}%", m.battery), 34.0).color(battery_color(m.battery, m.low_batt, m.charging)));
                    hint(ui, if m.charging { "Charging" } else { "On battery" });
                });
            }
            {
                let ui = ui2;
                panel(ui, "Power saving", |ui| {
                    let a = ui.add_enabled_ui(m.unread & UNREAD_SLEEP == 0, |ui| slider_row(ui, "Sleep after", &mut self.sleep_min, 1..=15, " min")).inner;
                    if a.drag_stopped() || (a.changed() && !a.dragged()) {
                        self.send(Job::MouseSleep(self.sleep_min * 60));
                    }
                    let b = ui.add_enabled_ui(m.unread & UNREAD_LOW_BATT == 0, |ui| slider_row(ui, "Low battery at", &mut self.low_batt, 5..=50, "%")).inner;
                    if b.drag_stopped() || (b.changed() && !b.dragged()) {
                        self.send(Job::MouseLowBatt(self.low_batt));
                    }
                    hint(ui, "RazerLite shows a Windows notification at this level.");
                });
            }
        });
    }
}
