//! Full window (design "app v2"): device tabs in the title bar, centered sub-tabs,
//! the device drawn in the middle, Synapse-style panels underneath.

mod games;
mod keyboard;
mod macros;
mod mouse;
mod mouse_customize;
mod settings;

pub use games::GamesUi;
pub use keyboard::{KeyDrag, RemapKind};
pub use mouse_customize::MouseRemap;

use super::theme::*;
use super::widgets::*;
use super::{App, Sub, Tab, UiExit, art};
use egui::{Align, Align2, Color32, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

const TITLE_H: f32 = 38.0;
const SUB_H: f32 = 48.0;

impl App {
    pub fn full(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let r = ui.max_rect();
        // No OS frame, so draw our own resize zones on the edges and corners.
        let resizing = !ctx.input(|i| i.viewport().maximized.unwrap_or(false)) && resize_edges(&ctx, r);
        let title = Rect::from_min_size(r.min, vec2(r.width(), TITLE_H));
        self.title_bar(ui, title, &ctx, resizing);

        let mut body = r;
        body.min.y += TITLE_H;
        if matches!(self.tab, Tab::Keyboard | Tab::Mouse) {
            let sub = Rect::from_min_size(body.min, vec2(r.width(), SUB_H));
            self.sub_bar(ui, sub);
            body.min.y += SUB_H;
        }
        if self.tab != Tab::Macros {
            self.stop_recording();
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
            if self.snap.synapse_running {
                centered(ui, 1000.0, |ui| self.synapse_banner(ui));
            }
            match self.tab {
                Tab::Keyboard => self.keyboard_tab(ui),
                Tab::Mouse => self.mouse_tab(ui),
                Tab::Macros => self.macros_tab(ui),
                Tab::Settings => self.settings_tab(ui, &ctx),
            }
            ui.add_space(24.0);
        });
    }

    // ------------------------------------------------------------ chrome

    fn title_bar(&mut self, ui: &mut Ui, r: Rect, ctx: &egui::Context, resizing: bool) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0, TOP);
        let drag = ui.interact(r, ui.scope_id().with("titlebar"), Sense::click_and_drag());
        if drag.drag_started() && !resizing {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let m = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!m));
        }
        let mut x = r.min.x + 14.0;
        art::logo(&p, Rect::from_center_size(pos2(x + 7.0, r.center().y), vec2(14.0, 14.0)));
        x += 22.0;
        let g = p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, "RAZERLITE", font(11.5), MUT);
        x = g.max.x + 14.0;

        let batt = self.snap.mouse.as_ref().map(|m| (m.battery, m.low_batt, m.charging));
        let tabs: [(Tab, &str); 4] = [(Tab::Mouse, "VIPER V3 PRO"), (Tab::Keyboard, "HUNTSMAN V2 ANALOG"), (Tab::Macros, "MACROS"), (Tab::Settings, "SETTINGS")];
        for (t, name) in tabs {
            let galley_w = ui.fonts_mut(|f| f.layout_no_wrap(name.into(), font(11.5), FG).size().x);
            let extra = if t == Tab::Mouse && batt.is_some() { 36.0 } else { 0.0 };
            let w = galley_w + 46.0 + extra;
            let tr = Rect::from_min_size(pos2(x, r.min.y), vec2(w, r.height()));
            let resp = ui.interact(tr, ui.scope_id().with(("tab", name)), Sense::click());
            let on = self.tab == t;
            if on {
                p.rect_filled(tr, 0, SUB);
                p.hline(tr.x_range(), tr.min.y + 1.0, Stroke::new(2.0, ACC));
            } else if resp.hovered() {
                p.rect_filled(tr, 0, alpha(FG, 8));
            }
            let col = if on || resp.hovered() { FG } else { Color32::from_rgb(0x9a, 0xa0, 0xa8) };
            let ir = Rect::from_center_size(pos2(tr.min.x + 18.0, tr.center().y), vec2(14.0, 14.0));
            match t {
                Tab::Mouse => art::mouse_icon(&p, ir, col),
                Tab::Keyboard => art::kb_icon(&p, ir, col),
                Tab::Macros => {
                    p.text(ir.center(), Align2::CENTER_CENTER, "⌁", font(14.0), col);
                }
                Tab::Settings => {
                    p.text(ir.center(), Align2::CENTER_CENTER, "⚙", font(13.0), col);
                }
            }
            p.text(pos2(tr.min.x + 32.0, tr.center().y), Align2::LEFT_CENTER, name, font(11.5), col);
            if let (Tab::Mouse, Some((b, warn, chg))) = (t, batt) {
                p.text(pos2(tr.max.x - 14.0, tr.center().y), Align2::RIGHT_CENTER, format!("{b}%"), font_sb(11.0), battery_color(b, warn, chg));
            }
            p.vline(tr.max.x, tr.y_range(), Stroke::new(1.0, alpha(FG, 8)));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.tab = t;
            }
            x += w;
        }

        // window buttons
        let mut bx = r.max.x;
        for (i, glyph) in ["✕", "▢", "—"].iter().enumerate() {
            let br = Rect::from_min_size(pos2(bx - 46.0, r.min.y), vec2(46.0, r.height()));
            let resp = ui.interact(br, ui.scope_id().with(("wb", i)), Sense::click());
            if resp.hovered() {
                p.rect_filled(br, 0, if i == 0 { Color32::from_rgb(0xc4, 0x2b, 0x1c) } else { alpha(FG, 16) });
            }
            p.text(br.center(), Align2::CENTER_CENTER, *glyph, font(if i == 1 { 13.0 } else { 12.0 }), if resp.hovered() { FG } else { MUT });
            if resp.clicked() {
                match i {
                    0 => {
                        let how = if self.cfg.close_to_tray { UiExit::Closed } else { UiExit::Quit };
                        self.close(ctx, how)
                    }
                    1 => {
                        let m = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!m));
                    }
                    _ => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                }
            }
            bx -= 46.0;
        }
    }

    fn sub_bar(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0, SUB);
        p.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, Color32::BLACK));
        let mut left = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(14.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
        let profile = match self.tab {
            Tab::Keyboard => self.snap.kb.as_ref().map(|k| k.profile),
            _ => Some(1),
        };
        if let Some(pid) = profile {
            let t = format!("Onboard profile {pid}");
            let tw = left.fonts_mut(|f| f.layout_no_wrap(t.clone(), font(12.5), FG).size().x);
            let (br, _) = left.allocate_exact_size(vec2(tw + 24.0, 28.0), Sense::hover());
            p.rect(br, 4, Color32::from_rgb(0x11, 0x12, 0x13), Stroke::new(1.0, BD), StrokeKind::Inside);
            p.text(pos2(br.min.x + 12.0, br.center().y), Align2::LEFT_CENTER, t, font(12.5), FG);
            pill(&mut left, "Saved on device", true);
        }
        // status, right side
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(14.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
        if self.snap.busy {
            right.add(egui::Spinner::new().size(14.0).color(ACC));
            right.label(RichText::new(&self.snap.status).size(12.0).color(MUT));
        } else if let Some(e) = &self.snap.error {
            right.label(RichText::new(e).size(12.0).color(BAD)).on_hover_text(e);
        } else {
            right.label(RichText::new(&self.snap.status).size(12.0).color(DIM));
        }

        // centered pills
        let items: &[(Sub, &str)] = match self.tab {
            Tab::Keyboard => &[(Sub::Customize, "CUSTOMIZE"), (Sub::Actuation, "ACTUATION"), (Sub::Lighting, "LIGHTING")],
            _ => &[(Sub::Customize, "CUSTOMIZE"), (Sub::Performance, "PERFORMANCE"), (Sub::Power, "POWER")],
        };
        let cur = if self.tab == Tab::Keyboard { self.kb_sub } else { self.mouse_sub };
        let widths: Vec<f32> = items.iter().map(|(_, t)| ui.fonts_mut(|f| f.layout_no_wrap((*t).into(), font_sb(11.5), FG).size().x) + 30.0).collect();
        let total: f32 = widths.iter().sum::<f32>() + 6.0 * (items.len() as f32 - 1.0);
        let mut x = r.center().x - total / 2.0;
        for (i, (s, t)) in items.iter().enumerate() {
            let pr = Rect::from_min_size(pos2(x, r.center().y - 14.0), vec2(widths[i], 28.0));
            let resp = ui.interact(pr, ui.scope_id().with(("pill", t)), Sense::click());
            let on = *s == cur;
            if on {
                p.rect_filled(pr, 14, ACC);
            }
            let col = if on {
                ON_ACC
            } else if resp.hovered() {
                FG
            } else {
                Color32::from_rgb(0xb8, 0xbc, 0xc2)
            };
            p.text(pr.center(), Align2::CENTER_CENTER, *t, if on { font_sb(11.5) } else { font(11.5) }, col);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                if self.tab == Tab::Keyboard {
                    self.kb_sub = *s;
                } else {
                    self.mouse_sub = *s;
                }
            }
            x += widths[i] + 6.0;
        }
    }

    fn synapse_banner(&mut self, ui: &mut Ui) {
        ui.add_space(12.0);
        egui::Frame::new().fill(alpha(WARN, 18)).stroke(Stroke::new(1.0, alpha(WARN, 64))).corner_radius(8).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(sb("Synapse is running.", 13.0).color(WARN));
                ui.label(RichText::new("It handles your keys and keeps the keyboard busy. Quit it from its tray icon, not Task Manager.").color(Color32::from_rgb(0xf5, 0xd3, 0x6b)).size(13.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if secondary(ui, if self.show_synapse_help { "Hide" } else { "How to" }, true).clicked() {
                        self.show_synapse_help = !self.show_synapse_help;
                    }
                });
            });
            if self.show_synapse_help {
                ui.add_space(6.0);
                for s in [
                    "1. Right-click the Razer icon in the tray → Quit. Your keyboard keeps working.",
                    "2. Don't end Synapse in Task Manager: its driver then swallows every keystroke until Synapse starts again.",
                    "3. To stop it starting with Windows: Task Manager → Startup apps → disable Razer Synapse / Razer App Engine.",
                    "4. Optional, later: uninstall Synapse, Chroma and App Engine, plus leftover \"Razer Control Device\" drivers.",
                ] {
                    ui.label(RichText::new(s).color(TXT).size(12.5));
                }
            }
        });
    }
}

// ------------------------------------------------------------ layout helpers

/// Resize handles for the undecorated window: 6 px edges, 14 px corners.
/// Returns true while the pointer is over one (so the title bar doesn't start a move).
fn resize_edges(ctx: &egui::Context, r: Rect) -> bool {
    use egui::{CursorIcon as C, ResizeDirection as D};
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return false };
    let (e, c) = (6.0, 14.0);
    let (l, rt, t, b) = (p.x - r.min.x, r.max.x - p.x, p.y - r.min.y, r.max.y - p.y);
    let dir = match () {
        _ if l < c && t < c => Some((D::NorthWest, C::ResizeNorthWest)),
        _ if rt < c && t < e => Some((D::NorthEast, C::ResizeNorthEast)),
        _ if l < c && b < c => Some((D::SouthWest, C::ResizeSouthWest)),
        _ if rt < c && b < c => Some((D::SouthEast, C::ResizeSouthEast)),
        _ if l < e => Some((D::West, C::ResizeWest)),
        _ if rt < e => Some((D::East, C::ResizeEast)),
        _ if t < 4.0 => Some((D::North, C::ResizeNorth)),
        _ if b < e => Some((D::South, C::ResizeSouth)),
        _ => None,
    };
    let Some((dir, cursor)) = dir else { return false };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
    true
}

fn centered(ui: &mut Ui, max_w: f32, add: impl FnOnce(&mut Ui)) {
    let w = ui.available_width().min(max_w);
    let pad = (ui.available_width() - w) / 2.0;
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(w);
            add(ui);
        });
    });
}

/// Centers a row by measuring it on the previous frame.
fn centered_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let id = ui.scope_id().with("centered_row_w");
    let w: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(0.0);
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
        let start = ui.cursor().min.x;
        add(ui);
        let used = ui.cursor().min.x - start - ui.spacing().item_spacing.x;
        if (used - w).abs() > 0.5 {
            ui.ctx().data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_repaint();
        }
    });
}

fn two_panels(ui: &mut Ui, add: impl FnOnce(&mut Ui, &mut Ui)) {
    centered(ui, 1000.0, |ui| {
        ui.columns(2, |c| {
            let (a, b) = c.split_at_mut(1);
            add(&mut a[0], &mut b[0]);
        });
    });
}

fn list_row(ui: &mut Ui, title: &str, desc: &str, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    let fill = if on {
        alpha(ACC, 30)
    } else if resp.hovered() {
        Color32::from_rgb(0x2c, 0x2e, 0x33)
    } else {
        SURF
    };
    ui.painter().rect(r, 5, fill, if on { Stroke::new(1.0, alpha(ACC, 110)) } else { Stroke::NONE }, StrokeKind::Inside);
    ui.painter().text(pos2(r.min.x + 12.0, r.center().y), Align2::LEFT_CENTER, title, if on { font_sb(13.5) } else { font(13.5) }, FG);
    ui.painter().text(pos2(r.max.x - 12.0, r.center().y), Align2::RIGHT_CENTER, desc, font(12.0), MUT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn setting(ui: &mut Ui, title: &str, desc: &str, v: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).color(FG).size(14.0));
            ui.label(RichText::new(desc).color(MUT).size(12.0));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            changed = switch(ui, v).changed();
        });
    });
    ui.add_space(6.0);
    changed
}

fn empty(ui: &mut Ui, title: &str, desc: &str) {
    ui.add_space(120.0);
    ui.vertical_centered(|ui| {
        ui.label(sb(title, 18.0).color(FG));
        ui.label(RichText::new(desc).color(MUT));
    });
}
