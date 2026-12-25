//! Tray popover (design A4 "live art").

use super::theme::*;
use super::widgets::*;
use super::{App, Mode, UiExit, art};
use crate::device::Effect;
use crate::state::{Job, UNREAD_BRIGHTNESS, UNREAD_EFFECT};
use egui::{Align, Color32, Layout, RichText, Sense, Stroke, StrokeKind, vec2};

const RATES: [u16; 4] = [1000, 2000, 4000, 8000];
/// The cable tops out at 1000 Hz.
const WIRED_RATES: [u16; 3] = [125, 500, 1000];
const SWATCHES: [[u8; 3]; 6] = [[68, 214, 44], [239, 68, 68], [59, 130, 246], [168, 85, 247], [249, 115, 22], [255, 255, 255]];

impl App {
    pub fn popover(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        let p = ui.painter();
        p.rect(full.shrink(0.5), 12, Color32::from_rgba_unmultiplied(0x1d, 0x1e, 0x21, 250), Stroke::new(1.0, alpha(FG, 28)), StrokeKind::Inside);

        let mut content = ui.new_child(egui::UiBuilder::new().max_rect(full.shrink2(vec2(14.0, 12.0))));
        let ui = &mut content;
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);

        // header
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            art::logo(ui.painter(), r);
            ui.label(sb("RazerLite", 14.0).color(FG));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(26.0, 24.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 6, alpha(FG, 18));
                }
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "⚙", font(15.0), if resp.hovered() { FG } else { MUT });
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Settings").clicked() {
                    self.close(&ctx, UiExit::OpenSettings);
                }
            });
        });
        sep(ui);

        let snap = self.snap.clone();
        if snap.mouse.is_none() && snap.kb.is_none() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(if snap.busy { "Looking for devices…" } else { "No Razer devices found" }).color(MUT));
            });
        }

        // mouse card
        if let Some(m) = &snap.mouse {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(72.0, 124.0), Sense::hover());
                let col = battery_color(m.battery, m.low_batt, m.charging);
                self.paint_mouse(ui.painter(), r.shrink(2.0), m.battery, col);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.label(sb("Viper V3 Pro", 14.0).color(FG));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(sb(format!("{}%", m.battery), 20.0).color(col));
                            if m.charging {
                                ui.label(RichText::new("charging").color(MUT).size(12.0));
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let dpi: Vec<String> = m.stages.stages.iter().map(|(x, _)| x.to_string()).collect();
                    let dpi: Vec<&str> = dpi.iter().map(String::as_str).collect();
                    let active = (m.stages.active as usize).checked_sub(1);
                    if let Some(i) = setting(ui, "DPI", &dpi, active) {
                        let mut s = m.stages.clone();
                        s.active = i as u8 + 1;
                        self.send(Job::MouseStages(s));
                    }
                    let rates: &[u16] = if m.wired { &WIRED_RATES } else { &RATES };
                    let labels: Vec<String> = rates.iter().map(|r| r.to_string()).collect();
                    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                    if let Some(i) = setting(ui, "Hz", &labels, rates.iter().position(|&r| r == m.polling)) {
                        self.send(Job::MousePolling(rates[i]));
                    }
                });
            });
            sep(ui);
        }

        // keyboard card
        if let Some(k) = &snap.kb {
            let t = ctx.input(|i| i.time) as f32;
            let animated = matches!(k.effect, Effect::Spectrum | Effect::WaveLeft | Effect::WaveRight | Effect::StarlightRandom | Effect::BreathingRandom);
            let mut col = Color32::from_rgb(k.color[0], k.color[1], k.color[2]);
            if animated {
                col = egui::ecolor::Hsva::new((t * 0.12).fract(), 0.8, 1.0, 1.0).into();
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
            if k.effect == Effect::Off {
                col = DIM;
            }
            let glow = if k.effect == Effect::Off { 0.0 } else { 0.35 + self.bright as f32 / 400.0 };
            ui.horizontal(|ui| {
                ui.label(sb("Huntsman V2 Analog", 14.0).color(FG));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    pill(ui, "Wired", true);
                });
            });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 120.0), Sense::hover());
            self.paint_kb_photo(ui.painter(), r.shrink2(vec2(2.0, 2.0)), k, col, (110.0 + self.bright as f32 * 0.55) as u8, glow);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Light").color(TXT));
                ui.spacing_mut().slider_width = ui.available_width() - 48.0;
                let known = k.unread & UNREAD_BRIGHTNESS == 0;
                let resp = ui.add_enabled(known, egui::Slider::new(&mut self.bright, 0..=255).show_value(false).trailing_fill(true));
                // Fixed width, so the number changing length doesn't move anything.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let value = if known { format!("{}%", self.bright as u32 * 100 / 255) } else { "?".into() };
                    ui.label(RichText::new(value).color(FG));
                });
                if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
                    self.send(Job::KbBrightness(self.bright));
                }
            });
            ui.horizontal(|ui| {
                const EFFECTS: [Effect; 3] = [Effect::Static, Effect::Spectrum, Effect::Off];
                let swatches = SWATCHES.len() as f32 * (18.0 + 6.0);
                let width = ui.available_width() - swatches - 4.0;
                if let Some(i) = seg_fill(ui, &["Static", "Spectrum", "Off"], EFFECTS.iter().position(|&e| e == k.effect && k.unread & UNREAD_EFFECT == 0), width) {
                    self.send(Job::KbEffect(EFFECTS[i], k.color, 2));
                }
                ui.add_space(4.0);
                for c in SWATCHES {
                    let (r, resp) = ui.allocate_exact_size(vec2(18.0, 28.0), Sense::click());
                    let r = egui::Rect::from_center_size(r.center(), vec2(18.0, 18.0));
                    ui.painter().rect_filled(r, 9, Color32::from_rgb(c[0], c[1], c[2]));
                    if k.unread & UNREAD_EFFECT == 0 && k.color == c && !matches!(k.effect, Effect::Spectrum | Effect::Off) {
                        ui.painter().circle_stroke(r.center(), 11.0, Stroke::new(1.5, FG));
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        let e = if matches!(k.effect, Effect::Static | Effect::Breathing | Effect::Reactive | Effect::Starlight) { k.effect } else { Effect::Static };
                        self.send(Job::KbEffect(e, c, 2));
                    }
                }
            });
        }

        // footer, pinned to the bottom with the warning right above it
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            // Sized up front: a bottom-up row only reserves a text line, and the button would grow
            // down into the padding.
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::left_to_right(Align::Center), |ui| {
                if primary(ui, "Open RazerLite", true).clicked() {
                    self.close(&ctx, UiExit::Open(Mode::Full));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let state = match (snap.busy, snap.status.starts_with("Reading")) {
                        (true, true) => "Reading…",
                        (true, false) => "Saving…",
                        _ => "Saved on device",
                    };
                    ui.label(RichText::new(state).color(MUT).size(12.0));
                });
            });
            if snap.synapse_running {
                ui.label(RichText::new("Synapse is running: quit it from its tray icon.").color(WARN).size(12.0));
            } else if let Some(e) = &snap.error {
                ui.label(RichText::new(e).color(BAD).size(12.0));
            }
        });
    }
}

/// A labelled row of choices; labels share a column so the controls line up.
fn setting(ui: &mut egui::Ui, label: &str, items: &[&str], selected: Option<usize>) -> Option<usize> {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(26.0, 28.0), Sense::hover());
        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, label, font(12.0), MUT);
        let width = ui.available_width();
        seg_fill(ui, items, selected, width)
    })
    .inner
}

fn sep(ui: &mut egui::Ui) {
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.min.y + 2.0, Stroke::new(1.0, alpha(FG, 14)));
    ui.add_space(6.0);
}
