//! Keyboard tab: stage, key actuation, remapping, lighting and layers.

use super::{centered_row, empty, list_row, setting, two_panels};
use crate::device::{self as d, Effect, KeyFn};
use crate::keymap;
use crate::state::Job;
use crate::ui::theme::*;
use crate::ui::widgets::*;
use crate::ui::{App, Sub, art, images};
use egui::{Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::collections::HashSet;

pub struct KeyDrag {
    origin: Pos2,
    base: HashSet<u8>,
    remove: bool,
}

type Preset = (&'static str, &'static str, f32, f32, Option<(f32, f32)>);
const PRESETS: [Preset; 4] = [
    ("Typing", "2.0 / 1.5 mm, all keys", 2.0, 1.5, None),
    ("Gaming", "WASD 1.5 / 1.3, rest 2.0 / 1.5", 2.0, 1.5, Some((1.5, 1.3))),
    ("Light touch", "1.5 / 1.2 mm, all keys", 1.5, 1.2, None),
    ("Deep", "3.0 / 2.4 mm, all keys", 3.0, 2.4, None),
];
const SWATCHES: [[u8; 3]; 7] = [[68, 214, 44], [239, 68, 68], [59, 130, 246], [168, 85, 247], [249, 115, 22], [234, 179, 8], [255, 255, 255]];

impl App {
    pub(super) fn keyboard_tab(&mut self, ui: &mut Ui) {
        let Some(kb) = self.snap.kb.clone() else {
            empty(ui, "Huntsman V2 Analog not found", "Plug it in, then open this tab again.");
            return;
        };
        // stage
        let stage_h = 380.0;
        let (stage, _) = ui.allocate_exact_size(vec2(ui.available_width(), stage_h), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(stage, 0, Color32::from_rgb(0x1b, 0x1c, 0x1e));
        let lit = self.kb_sub == Sub::Lighting;
        // Preview the hovered effect/color (set by the Lighting panel last frame).
        let mut shown = kb.clone();
        let preview = if lit { self.light_preview.take() } else { None };
        if let Some((e, c)) = preview {
            shown.effect = e;
            if e.uses_color() {
                shown.color = c;
            }
            if e == Effect::Breathing || e == Effect::BreathingRandom {
                let t = ui.input(|i| i.time) as f32;
                let k = 0.15 + 0.85 * (0.5 - 0.5 * (t * 2.4).cos());
                shown.brightness = (shown.brightness as f32 * k) as u8;
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        }
        let glow_col = match shown.effect {
            Effect::Off => None,
            Effect::Spectrum | Effect::WaveLeft | Effect::WaveRight | Effect::StarlightRandom | Effect::BreathingRandom => {
                let t = ui.input(|i| i.time) as f32;
                if lit {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
                }
                Some(egui::ecolor::Hsva::new((t * 0.1).fract(), 0.8, 1.0, 1.0).into())
            }
            _ => Some(Color32::from_rgb(shown.color[0], shown.color[1], shown.color[2])),
        };
        self.draw_keyboard(ui, stage.shrink2(vec2(40.0, 30.0)), &shown, glow_col);

        ui.add_space(8.0);
        centered_row(ui, |ui| {
            if outline(ui, "Select all keys").clicked() {
                self.sel = keymap::all_ids().into_iter().collect();
            }
            if outline(ui, "Deselect all keys").clicked() {
                self.sel.clear();
            }
            if outline(ui, "WASD").clicked() {
                self.sel = keymap::WASD.into_iter().collect();
            }
            pill(ui, &format!("{} selected", self.sel.len()), !self.sel.is_empty());
        });
        ui.add_space(14.0);

        match self.kb_sub {
            Sub::Customize => self.kb_customize(ui, &kb),
            Sub::Lighting => self.kb_lighting(ui, &kb),
            _ => self.kb_actuation(ui, &kb),
        }
    }

    fn draw_keyboard(&mut self, ui: &mut Ui, area: Rect, kb: &crate::state::KbState, glow: Option<Color32>) {
        let (keys, size) = art::kb_units();
        let p = ui.painter().clone();
        let imgs = self.images.clone();

        // Screen rects for every key, plus the clickable body.
        let (body, rects, u, photo): (Rect, Vec<(u8, &str, Rect)>, f32, bool) = if let (Some(base), Some(full), Some(lights)) = (&imgs.kb_base, &imgs.kb, &imgs.kb_glow) {
            let (r, s) = full.fit(area);
            // Lighting: original render for rainbow effects, grey base + tinted light layer otherwise.
            match kb.effect {
                Effect::Spectrum | Effect::WaveLeft | Effect::WaveRight | Effect::StarlightRandom | Effect::BreathingRandom => {
                    full.paint(&p, r, Color32::from_gray(((kb.brightness as f32 / 255.0) * 155.0 + 100.0) as u8))
                }
                Effect::Off => base.paint(&p, r, Color32::WHITE),
                _ => {
                    base.paint(&p, r, Color32::WHITE);
                    if let Some(g) = glow {
                        lights.paint(&p, r, alpha(g, (kb.brightness as f32 * 0.85 + 30.0).min(255.0) as u8));
                    }
                }
            }
            let to_screen = |q: Pos2| r.min + (q - full.bbox.min) * s;
            let rects = keys
                .iter()
                .map(|(id, l, k)| {
                    let px_min = images::KB_ORIGIN + k.min.to_vec2() * images::KB_UNIT;
                    let px_max = images::KB_ORIGIN + k.max.to_vec2() * images::KB_UNIT;
                    (*id, *l, Rect::from_min_max(to_screen(px_min), to_screen(px_max)))
                })
                .collect();
            (r, rects, images::KB_UNIT * s, true)
        } else {
            let pad_t = 0.9;
            let pad = 0.42;
            let u = (area.width() / (size.x + pad * 2.0)).min(area.height() / (size.y + pad_t + pad)).min(44.0);
            let body = Rect::from_center_size(area.center(), vec2((size.x + pad * 2.0) * u, (size.y + pad_t + pad) * u));
            let o = body.min + vec2(pad * u, pad_t * u);
            p.rect_filled(body.translate(vec2(0.0, 10.0)).expand(6.0), 18, Color32::from_black_alpha(90));
            p.rect(body, 14, Color32::from_rgb(0x23, 0x25, 0x29), Stroke::new(1.0, Color32::from_rgb(0x3a, 0x3d, 0x43)), StrokeKind::Inside);
            art::logo(&p, Rect::from_min_size(body.min + vec2(0.45 * u, 0.28 * u), vec2(0.34 * u, 0.34 * u)));
            for i in 0..4 {
                let c = pos2(body.max.x - (0.55 + i as f32 * 0.5) * u, body.min.y + 0.45 * u);
                let rr = if i == 0 { 0.26 * u } else { 0.16 * u };
                p.circle(c, rr, Color32::from_rgb(0x12, 0x13, 0x15), Stroke::new(1.0, Color32::from_rgb(0x48, 0x4b, 0x52)));
            }
            let rects = keys.iter().map(|(id, l, k)| (*id, *l, Rect::from_min_size(o + k.min.to_vec2() * u, k.size() * u))).collect();
            (body, rects, u, false)
        };
        self.kb_scale = u;

        // Software layers: tint every key with what the tray app is sending.
        if self.kb_sub == Sub::Lighting && self.cfg.layers_on && self.cfg.layers.iter().any(|l| l.on) {
            let t = ui.input(|i| i.time) as f32;
            for (id, _, kr) in &rects {
                if let Some(&(x, y)) = self.layer_pos.get(id) {
                    let c = self.layer_r.color_at(&self.cfg.layers, x, y, t).map(|v| (v * 255.0) as u8);
                    p.rect_filled(kr.shrink(u * 0.06), 4, Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 190));
                }
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
        }

        // interaction
        let resp = ui.interact(body, ui.scope_id().with("kbd"), Sense::click_and_drag());
        let pointer = ui.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
        let key_at = |pt: Pos2| rects.iter().find(|(_, _, r)| r.contains(pt)).map(|x| x.0);
        if resp.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pointer.unwrap_or_default());
            let remove = ui.input(|i| i.modifiers.alt);
            let base = if ui.input(|i| i.modifiers.ctrl || i.modifiers.shift || i.modifiers.alt) || self.kb_sub != Sub::Customize { self.sel.clone() } else { HashSet::new() };
            self.drag = Some(KeyDrag { origin, base, remove });
        }
        let mut marquee = None;
        if let (Some(dg), Some(pt)) = (&self.drag, pointer)
            && resp.dragged()
        {
            let m = Rect::from_two_pos(dg.origin, pt);
            marquee = Some(m);
            let mut s = dg.base.clone();
            for (id, _, kr) in &rects {
                if kr.intersects(m) {
                    if dg.remove {
                        s.remove(id);
                    } else {
                        s.insert(*id);
                    }
                }
            }
            self.sel = s;
        }
        if resp.drag_stopped() {
            self.drag = None;
        }
        if resp.clicked()
            && let Some(id) = pointer.and_then(key_at)
        {
            if self.kb_sub == Sub::Customize && !ui.input(|i| i.modifiers.ctrl || i.modifiers.shift) {
                self.sel.clear();
                self.sel.insert(id);
            } else if !self.sel.remove(&id) {
                self.sel.insert(id);
            }
            self.on_key_selected(kb);
        }

        // keys
        let fsz = (u * 0.27).clamp(8.5, 12.0);
        // Only label keys that differ from the usual press point (or are selected) so the photo stays readable.
        let common = {
            let mut c: std::collections::HashMap<u8, usize> = std::collections::HashMap::new();
            for (p, _) in kb.thresholds.values() {
                *c.entry(*p).or_default() += 1;
            }
            c.into_iter().max_by_key(|x| x.1).map(|x| x.0)
        };
        let hovered = if resp.hovered() { pointer.and_then(key_at) } else { None };
        for (id, label, kr) in &rects {
            let kr = if photo { kr.shrink2(vec2(u * 0.05, u * 0.05)) } else { kr.shrink(0.5) };
            let sel = self.sel.contains(id);
            if photo {
                if sel {
                    p.rect(kr, 4, alpha(ACC, 70), Stroke::new(1.6, ACC), StrokeKind::Inside);
                } else if hovered == Some(*id) {
                    p.rect_stroke(kr, 4, Stroke::new(1.2, alpha(FG, 200)), StrokeKind::Inside);
                }
            } else {
                if let Some(g) = glow {
                    let a = (kb.brightness as f32 / 255.0 * 120.0) as u8;
                    p.rect_filled(kr.expand(2.5), 7, alpha(g, a / 3));
                    p.rect_filled(kr.expand(1.0), 6, alpha(g, a / 2));
                }
                let fill = if sel { Color32::from_rgb(0x24, 0x3d, 0x1d) } else { Color32::from_rgb(0x15, 0x16, 0x18) };
                let st = if sel {
                    Stroke::new(1.5, ACC)
                } else if hovered == Some(*id) {
                    Stroke::new(1.0, Color32::from_rgb(0x6a, 0x70, 0x78))
                } else {
                    Stroke::new(1.0, Color32::from_rgb(0x2e, 0x31, 0x36))
                };
                p.rect(kr, 5, fill, st, StrokeKind::Inside);
                p.text(kr.min + vec2(5.0, 3.0), Align2::LEFT_TOP, *label, font(fsz), if sel { FG } else { TXT });
            }
            // value
            let (txt, col) = match self.kb_sub {
                Sub::Customize if *id == keymap::FN_KEY => (String::new(), DIM),
                Sub::Customize => match kb.functions.get(&(*id, self.layer)) {
                    Some(f) => fn_badge(*id, *f).unwrap_or((String::new(), DIM)),
                    None => (String::new(), DIM),
                },
                Sub::Lighting => (String::new(), DIM),
                _ => match kb.thresholds.get(id) {
                    Some(&(pr, _)) if pr != d::KB_DEFAULT && (!photo || sel || Some(pr) != common) => {
                        (format!("{:.1}", d::byte_to_mm(pr)), if sel { Color32::from_rgb(0xbf, 0xf3, 0xb3) } else { ACC2 })
                    }
                    Some(_) if !photo => ("·".into(), DIM),
                    _ => (String::new(), DIM),
                },
            };
            if !txt.is_empty() && u > 22.0 {
                let f = font(fsz * 0.85);
                if photo {
                    let g = p.layout_no_wrap(txt, f, col);
                    let tr = Rect::from_min_size(kr.max - g.size() - vec2(5.0, 3.0), g.size() + vec2(4.0, 1.0));
                    p.rect_filled(tr, 3, Color32::from_black_alpha(185));
                    p.galley(tr.min + vec2(2.0, 0.5), g, col);
                } else {
                    p.text(kr.max - vec2(4.0, 2.0), Align2::RIGHT_BOTTOM, txt, f, col);
                }
            }
        }
        if let Some(m) = marquee {
            p.rect(m, 0, alpha(ACC, 26), Stroke::new(1.0, ACC), StrokeKind::Inside);
        }
        if let (Some(id), None) = (hovered, &self.drag) {
            let tip = match kb.thresholds.get(&id) {
                Some(&(pr, rl)) if pr != d::KB_DEFAULT => format!("{}  ·  ↓ {:.1} mm  ↑ {:.1} mm", keymap::label(id), d::byte_to_mm(pr), d::byte_to_mm(rl)),
                _ => format!("{}  ·  factory default", keymap::label(id)),
            };
            resp.on_hover_text_at_pointer(tip);
        }
    }

    fn on_key_selected(&mut self, kb: &crate::state::KbState) {
        if self.sel.len() == 1 {
            let id = *self.sel.iter().next().unwrap();
            if let Some(&(pr, rl)) = kb.thresholds.get(&id)
                && pr != d::KB_DEFAULT
            {
                self.press_mm = (d::byte_to_mm(pr) * 10.0).round() / 10.0;
                self.release_mm = (d::byte_to_mm(rl) * 10.0).round() / 10.0;
            }
            if let Some(f) = kb.functions.get(&(id, self.layer)) {
                self.load_remap(id, *f);
            }
        }
    }

    /// Point the Customize controls at what a key currently does.
    fn load_remap(&mut self, id: u8, f: KeyFn) {
        self.remap_turbo = false;
        self.remap_kind = match f {
            KeyFn::Key { hid, mods } if Some(hid) == keymap::default_hid(id) && mods == 0 => RemapKind::Default,
            KeyFn::Key { hid, mods } => {
                self.remap_hid = hid;
                self.remap_mods = mods;
                RemapKind::Keyboard
            }
            KeyFn::Turbo { hid, mods, interval_ms } => {
                self.remap_hid = hid;
                self.remap_mods = mods;
                self.remap_turbo = true;
                self.remap_rate = (1000 / interval_ms.max(1)).clamp(1, 30) as u8;
                RemapKind::Keyboard
            }
            KeyFn::Mouse(b) => {
                self.remap_mouse = b;
                RemapKind::Mouse
            }
            KeyFn::DoubleClick => {
                self.remap_mouse = 0;
                RemapKind::Mouse
            }
            KeyFn::Media(m) => {
                self.remap_media = m;
                RemapKind::Media
            }
            KeyFn::WinShortcut(w) => {
                self.remap_win = w;
                RemapKind::Windows
            }
            KeyFn::Power(x) => {
                self.remap_power = x;
                RemapKind::Power
            }
            KeyFn::Hypershift => RemapKind::Hypershift,
            KeyFn::Disabled => RemapKind::Disable,
            KeyFn::Other(_) => RemapKind::Default,
        };
    }

    /// The function the Customize controls describe (None = what's printed on the key).
    fn remap_target(&self) -> Option<KeyFn> {
        Some(match self.remap_kind {
            RemapKind::Default => return None,
            RemapKind::Keyboard if self.remap_turbo => KeyFn::Turbo { hid: self.remap_hid, mods: self.remap_mods, interval_ms: 1000 / self.remap_rate.max(1) as u16 },
            RemapKind::Keyboard => KeyFn::Key { hid: self.remap_hid, mods: self.remap_mods },
            RemapKind::Mouse if self.remap_mouse == 0 => KeyFn::DoubleClick,
            RemapKind::Mouse => KeyFn::Mouse(self.remap_mouse),
            RemapKind::Media => KeyFn::Media(self.remap_media),
            RemapKind::Windows => KeyFn::WinShortcut(self.remap_win),
            RemapKind::Power => KeyFn::Power(self.remap_power),
            RemapKind::Hypershift => KeyFn::Hypershift,
            RemapKind::Disable => KeyFn::Disabled,
        })
    }

    fn selected_or_all(&self) -> Vec<u8> {
        let mut v: Vec<u8> = if self.sel.is_empty() { keymap::all_ids() } else { self.sel.iter().copied().collect() };
        v.sort();
        v
    }

    fn kb_actuation(&mut self, ui: &mut Ui, kb: &crate::state::KbState) {
        let loaded = kb.keys_loaded;
        two_panels(ui, |ui, ui2| {
            {
                panel(ui, "Actuation", |ui| {
                    hint(ui, "Where a key presses and releases. A bigger gap stops double typing.");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        self.dual_slider(ui);
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            ui.add_space(30.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(ACC));
                                ui.label(RichText::new("Press at").color(TXT));
                                ui.label(sb(format!("{:.1} mm", self.press_mm), 14.0).color(FG));
                            });
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(INFO));
                                ui.label(RichText::new("Release at").color(TXT));
                                ui.label(sb(format!("{:.1} mm", self.release_mm), 14.0).color(FG));
                            });
                            ui.add_space(8.0);
                            hint(ui, &format!("Release distance {:.1} mm", self.press_mm - self.release_mm));
                            hint(ui, "Drag the green dot for press,\nthe blue dot for release.");
                        });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let n = self.sel.len();
                        let (pb, rb) = (d::mm_to_byte(self.press_mm), d::mm_to_byte(self.release_mm));
                        if ui.add_enabled_ui(loaded && n > 0, |ui| link(ui, &format!("Apply to {n} selected"))).inner.clicked() && n > 0 {
                            self.send(Job::KbThresholds { keys: self.selected_or_all(), press: pb, release: rb });
                        }
                        if ui.add_enabled_ui(loaded, |ui| link(ui, "Apply to all keys")).inner.clicked() {
                            self.send(Job::KbThresholds { keys: keymap::all_ids(), press: pb, release: rb });
                        }
                        if ui.add_enabled_ui(loaded, |ui| link(ui, "Reset to default")).inner.clicked() {
                            self.send(Job::KbThresholds { keys: self.selected_or_all(), press: d::KB_DEFAULT, release: d::KB_DEFAULT });
                        }
                    });
                });
            }
            {
                let ui = ui2;
                panel(ui, "Presets", |ui| {
                    hint(ui, "One click. Writes to the keyboard.");
                    ui.add_space(4.0);
                    for (name, desc, p, r, wasd) in PRESETS {
                        let resp = list_row(ui, name, desc, false);
                        if resp.clicked() && loaded {
                            self.press_mm = p;
                            self.release_mm = r;
                            let all = keymap::all_ids();
                            match wasd {
                                Some((wp, wr)) => {
                                    let rest: Vec<u8> = all.into_iter().filter(|k| !keymap::WASD.contains(k)).collect();
                                    self.send(Job::KbThresholds { keys: rest, press: d::mm_to_byte(p), release: d::mm_to_byte(r) });
                                    self.send(Job::KbThresholds { keys: keymap::WASD.to_vec(), press: d::mm_to_byte(wp), release: d::mm_to_byte(wr) });
                                }
                                None => self.send(Job::KbThresholds { keys: all, press: d::mm_to_byte(p), release: d::mm_to_byte(r) }),
                            }
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Rapid Trigger and Snap Tap run inside Synapse's software on this keyboard, so they aren't available here.").color(DIM).size(12.0));
                });
            }
        });
        ui.add_space(14.0);
        two_panels(ui, |ui, ui2| {
            {
                panel(ui, "Polling rate", |ui| {
                    hint(ui, "How often the keyboard reports to the PC.");
                    let cur = [1u8, 2, 8].iter().position(|&c| c == kb.polling);
                    if let Some(i) = seg(ui, &["1000 Hz", "500 Hz", "125 Hz"], cur, true) {
                        self.send(Job::KbPolling([1, 2, 8][i]));
                    }
                });
            }
            {
                let ui = ui2;
                panel(ui, "Debounce", |ui| {
                    hint(ui, "3–5 ms release debounce stops chatter.");
                    // Writing without having read it would replace the parts not shown here with zeros.
                    let known = kb.unread & crate::state::UNREAD_DEBOUNCE == 0;
                    let (a, b) = ui.add_enabled_ui(known, |ui| (slider_row(ui, "Press", &mut self.debounce[0], 0..=20, " ms"), slider_row(ui, "Release", &mut self.debounce[2], 0..=20, " ms"))).inner;
                    if [a, b].iter().any(|r| r.drag_stopped() || (r.changed() && !r.dragged())) {
                        self.send(Job::KbDebounce(self.debounce));
                    }
                });
            }
        });
    }

    /// Vertical 1.5 (top) .. 3.6 mm (bottom) track with press (green) and release (blue) thumbs.
    fn dual_slider(&mut self, ui: &mut Ui) {
        let (r, resp) = ui.allocate_exact_size(vec2(120.0, 220.0), Sense::click_and_drag());
        let p = ui.painter();
        let track_x = r.min.x + 84.0;
        let (top, bot) = (r.min.y + 14.0, r.max.y - 14.0);
        let (lo, hi) = (1.0f32, 3.6f32);
        let y_of = |mm: f32| top + (mm - lo) / (hi - lo) * (bot - top);
        let mm_of = |y: f32| ((lo + ((y - top) / (bot - top)).clamp(0.0, 1.0) * (hi - lo)) * 10.0).round() / 10.0;
        p.line_segment([pos2(track_x, top), pos2(track_x, bot)], Stroke::new(4.0, Color32::from_rgb(0x33, 0x36, 0x3c)));
        p.line_segment([pos2(track_x, y_of(self.release_mm)), pos2(track_x, y_of(self.press_mm))], Stroke::new(4.0, ACC));
        p.text(pos2(track_x + 14.0, top), Align2::LEFT_CENTER, "1.0", font(10.5), DIM);
        p.text(pos2(track_x + 14.0, bot), Align2::LEFT_CENTER, "3.6", font(10.5), DIM);
        p.text(pos2(track_x + 14.0, y_of(1.5)), Align2::LEFT_CENTER, "1.5", font(10.5), DIM);
        if let Some(pt) = resp.interact_pointer_pos() {
            if resp.drag_started() || resp.clicked() || self.slider_grab.is_none() {
                let dp = (pt.y - y_of(self.press_mm)).abs();
                let dr = (pt.y - y_of(self.release_mm)).abs();
                self.slider_grab = Some(dp <= dr);
            }
            let v = mm_of(pt.y);
            if self.slider_grab == Some(true) {
                self.press_mm = v.clamp(1.5, 3.6).max(self.release_mm + 0.1);
            } else {
                self.release_mm = v.clamp(1.0, self.press_mm - 0.1);
            }
        }
        if resp.drag_stopped() || (!resp.dragged() && !resp.is_pointer_button_down_on()) {
            self.slider_grab = None;
        }
        for (mm, col, label) in [(self.release_mm, INFO, "release"), (self.press_mm, ACC, "press")] {
            let c = pos2(track_x, y_of(mm));
            p.circle(c, 9.0, col, Stroke::new(3.0, PANEL));
            let tr = Rect::from_min_size(pos2(r.min.x, c.y - 10.0), vec2(66.0, 20.0));
            p.rect_filled(tr, 3, if label == "press" { RAISED } else { Color32::from_rgb(0x1e, 0x3a, 0x5f) });
            p.text(tr.center(), Align2::CENTER_CENTER, format!("{mm:.1} mm"), font(11.5), if label == "press" { FG } else { Color32::from_rgb(0xbc, 0xd9, 0xff) });
        }
        resp.on_hover_cursor(egui::CursorIcon::ResizeVertical);
    }

    fn kb_customize(&mut self, ui: &mut Ui, kb: &crate::state::KbState) {
        let n = self.sel.len();
        let title = match n {
            0 => "Key".to_string(),
            1 => format!("Key  {}", keymap::label(*self.sel.iter().next().unwrap())),
            _ => format!("{n} keys"),
        };
        two_panels(ui, |ui, ui2| {
            {
                panel(ui, &title, |ui| {
                    hint(ui, if n == 0 { "Click a key above. Ctrl+click or drag for several." } else { "Pick what it does. Saved on the keyboard, works without the app." });
                    ui.add_space(4.0);
                    for k in RemapKind::ALL {
                        if list_row(ui, k.name(), k.desc(), self.remap_kind == k).clicked() {
                            self.remap_kind = k;
                        }
                        if self.remap_kind == k && matches!(k, RemapKind::Keyboard | RemapKind::Mouse | RemapKind::Media | RemapKind::Windows | RemapKind::Power) {
                            ui.add_space(2.0);
                            self.remap_options(ui);
                            ui.add_space(6.0);
                        }
                    }
                    ui.add_space(8.0);
                    let can = n > 0 && kb.keys_loaded;
                    if primary(ui, &format!("Save to {n} key{}", if n == 1 { "" } else { "s" }), can).clicked() {
                        let keys: Vec<u8> = self.selected_or_all();
                        self.send(Job::KbFunction { keys, mode: self.layer, f: self.remap_target() });
                    }
                });
            }
            {
                let ui = ui2;
                panel(ui, "Layer", |ui| {
                    hint(ui, "Hypershift: hold Fn (or a key set to Hypershift) for a second layer.");
                    if let Some(i) = seg(ui, &["Standard", "Hypershift"], Some(self.layer as usize), true) {
                        self.layer = i as u8;
                        self.on_key_selected(kb);
                    }
                    ui.add_space(10.0);
                    let changed: Vec<String> = keymap::all_ids()
                        .into_iter()
                        .filter(|&id| id != keymap::FN_KEY)
                        .filter_map(|id| {
                            let f = kb.functions.get(&(id, self.layer))?;
                            fn_badge(id, *f).map(|_| format!("{} → {}", keymap::label(id), fn_long(*f)))
                        })
                        .collect();
                    ui.label(sb(format!("Changed keys ({})", changed.len()), 13.0).color(FG));
                    if changed.is_empty() {
                        hint(ui, "None. Every key does what's printed on it.");
                    }
                    for s in changed.iter().take(14) {
                        ui.label(RichText::new(s).color(TXT).size(12.5));
                    }
                    if changed.len() > 14 {
                        hint(ui, &format!("…and {} more", changed.len() - 14));
                    }
                });
                ui.add_space(14.0);
                panel(ui, "Gaming mode", |ui| {
                    hint(ui, "Disables the Windows and Menu keys on the keyboard itself.");
                    let on = [127u8, 129].iter().all(|k| matches!(kb.functions.get(&(*k, 0)), Some(KeyFn::Disabled)));
                    let mut v = on;
                    ui.horizontal(|ui| {
                        if switch(ui, &mut v).changed() && kb.keys_loaded {
                            self.send(Job::KbFunction { keys: vec![127, 129], mode: 0, f: if v { Some(KeyFn::Disabled) } else { None } });
                        }
                        ui.label(RichText::new(if on { "On: Win and Menu do nothing" } else { "Off" }).color(TXT));
                    });
                });
                ui.add_space(14.0);
                panel(ui, "Not on the keyboard", |ui| {
                    hint(ui, "Synapse does these in software through its driver, so they need RazerLite running in the background. Not supported on keys yet (macros work on mouse buttons):");
                    ui.label(RichText::new("Controller / joystick (gamepad emulation) · Launch program · Macros · Switch lighting effect · Inter-device").color(DIM).size(12.5));
                });
            }
        });
    }

    fn remap_options(&mut self, ui: &mut Ui) {
        ui.indent("remap_opts", |ui| match self.remap_kind {
            RemapKind::Keyboard => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Sends").color(TXT));
                    egui::ComboBox::from_id_salt("remap_key").selected_text(keymap::hid_name(self.remap_hid)).height(320.0).show_ui(ui, |ui| {
                        for id in keymap::all_ids() {
                            if let Some(h) = keymap::default_hid(id) {
                                ui.selectable_value(&mut self.remap_hid, h, keymap::label(id));
                            }
                        }
                    });
                    for (bit, name) in [(1u8, "Ctrl"), (2, "Shift"), (4, "Alt"), (8, "Win")] {
                        let mut on = self.remap_mods & bit != 0;
                        if ui.checkbox(&mut on, name).changed() {
                            self.remap_mods ^= bit;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.remap_turbo, "Turbo (repeat while held)");
                    if self.remap_turbo {
                        ui.add(egui::Slider::new(&mut self.remap_rate, 1..=30).suffix(" /s"));
                    }
                });
            }
            RemapKind::Mouse => {
                ui.horizontal_wrapped(|ui| {
                    for (name, code) in d::MOUSE_BUTTONS.iter().copied().chain(std::iter::once(("Double click", 0u8))) {
                        if chip(ui, name, self.remap_mouse == code).clicked() {
                            self.remap_mouse = code;
                        }
                    }
                });
            }
            RemapKind::Media => {
                ui.horizontal_wrapped(|ui| {
                    for (name, code) in d::MEDIA_KEYS {
                        if chip(ui, name, self.remap_media == code).clicked() {
                            self.remap_media = code;
                        }
                    }
                });
            }
            RemapKind::Windows => {
                ui.horizontal_wrapped(|ui| {
                    for (name, code) in d::WIN_SHORTCUTS {
                        if chip(ui, name, self.remap_win == code).clicked() {
                            self.remap_win = code;
                        }
                    }
                });
            }
            RemapKind::Power => {
                ui.horizontal_wrapped(|ui| {
                    for (name, code) in d::POWER_KEYS {
                        if chip(ui, name, self.remap_power == code).clicked() {
                            self.remap_power = code;
                        }
                    }
                });
            }
            _ => {}
        });
    }

    fn kb_lighting(&mut self, ui: &mut Ui, kb: &crate::state::KbState) {
        two_panels(ui, |ui, ui2| {
            {
                panel(ui, "Effect", |ui| {
                    hint(ui, "Runs on the keyboard itself.");
                    ui.add_space(4.0);
                    for e in Effect::ALL {
                        let row = list_row(ui, e.name(), "", kb.effect == e);
                        if row.hovered() && kb.effect != e {
                            self.light_preview = Some((e, self.light_color));
                        }
                        if row.clicked() {
                            if self.cfg.layers_on {
                                self.cfg.layers_on = false;
                                self.cfg.save();
                            }
                            self.send(Job::KbEffect(e, self.light_color, self.light_speed));
                        }
                    }
                });
            }
            {
                let ui = ui2;
                panel(ui, "Color & brightness", |ui| {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        for c in SWATCHES {
                            let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                            ui.painter().rect_filled(r, 6, Color32::from_rgb(c[0], c[1], c[2]));
                            if self.light_color == c {
                                ui.painter().rect_stroke(r.expand(1.5), 7, Stroke::new(2.0, FG), StrokeKind::Outside);
                            }
                            if resp.hovered() && kb.effect.uses_color() {
                                self.light_preview = Some((kb.effect, c));
                            }
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                self.light_color = c;
                                if kb.effect.uses_color() {
                                    self.send(Job::KbEffect(kb.effect, c, self.light_speed));
                                }
                            }
                        }
                        if ui.color_edit_button_srgb(&mut self.light_color).changed() && kb.effect.uses_color() {
                            self.send(Job::KbEffect(kb.effect, self.light_color, self.light_speed));
                        }
                    });
                    ui.add_space(8.0);
                    let r = slider_row(ui, "Brightness", &mut self.bright, 0..=255, "");
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        self.send(Job::KbBrightness(self.bright));
                    }
                    if kb.effect.uses_speed() {
                        ui.horizontal(|ui| {
                            ui.add_sized(vec2(130.0, 22.0), egui::Label::new(RichText::new("Speed").color(TXT)));
                            if let Some(i) = seg(ui, &["Fast", "Medium", "Slow"], Some(self.light_speed as usize - 1), false) {
                                self.light_speed = i as u8 + 1;
                                self.send(Job::KbEffect(kb.effect, self.light_color, self.light_speed));
                            }
                        });
                    }
                });
            }
        });
        ui.add_space(12.0);
        self.kb_layers(ui, kb);
    }

    fn kb_layers(&mut self, ui: &mut Ui, kb: &crate::state::KbState) {
        use crate::lighting::{Kind, Layer};
        panel(ui, "Layers", |ui| {
            hint(
                ui,
                "Stack effects, e.g. Ripple on top of Spectrum. Drawn by RazerLite's tray app and sent to the keyboard live, so the tray app must be running and Synapse closed. Picking an effect above turns layers off.",
            );
            ui.add_space(6.0);
            let mut changed = false;
            let was_on = self.cfg.layers_on;
            if setting(ui, "Use layers", "Replaces the keyboard's own effect while on.", &mut self.cfg.layers_on) {
                changed = true;
                if self.cfg.layers_on && self.cfg.layers.is_empty() {
                    self.cfg.layers = vec![Layer::new(Kind::Spectrum, self.light_color), Layer::new(Kind::Ripple, [255, 255, 255])];
                }
                if was_on && !self.cfg.layers_on {
                    // Give the keyboard its own effect back.
                    self.send(Job::KbEffect(kb.effect, self.light_color, self.light_speed));
                }
            }
            ui.add_space(6.0);
            let n = self.cfg.layers.len();
            let mut action: Option<(usize, i32)> = None; // (index, -1 up / +1 down / 0 delete)
            // Top layer first, like an image editor.
            for i in (0..n).rev() {
                ui.horizontal(|ui| {
                    let l = &mut self.cfg.layers[i];
                    changed |= ui.checkbox(&mut l.on, "").changed();
                    egui::ComboBox::from_id_salt(("layer_kind", i)).width(110.0).selected_text(l.kind.name()).show_ui(ui, |ui| {
                        for k in Kind::ALL {
                            changed |= ui.selectable_value(&mut l.kind, k, k.name()).changed();
                        }
                    });
                    if l.kind.uses_color() {
                        changed |= ui.color_edit_button_srgb(&mut l.color).changed();
                    }
                    if l.kind != Kind::Static
                        && let Some(s) = seg(ui, &["Fast", "Medium", "Slow"], Some(l.speed.clamp(1, 3) as usize - 1), false)
                    {
                        l.speed = s as u8 + 1;
                        changed = true;
                    }
                    if l.kind.is_overlay() {
                        ui.label(RichText::new("on top").size(11.0).color(MUT));
                    }
                    if i + 1 < n && ui.small_button("Up").clicked() {
                        action = Some((i, 1));
                    }
                    if i > 0 && ui.small_button("Down").clicked() {
                        action = Some((i, -1));
                    }
                    if ui.small_button("Remove").clicked() {
                        action = Some((i, 0));
                    }
                });
            }
            match action {
                Some((i, 0)) => {
                    self.cfg.layers.remove(i);
                    changed = true;
                }
                Some((i, d)) => {
                    self.cfg.layers.swap(i, (i as i32 + d) as usize);
                    changed = true;
                }
                None => {}
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Add layer:").color(TXT));
                for k in Kind::ALL {
                    if ui.small_button(k.name()).clicked() {
                        self.cfg.layers.push(Layer::new(k, self.light_color));
                        changed = true;
                    }
                }
            });
            if changed {
                self.cfg.save();
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RemapKind {
    Default,
    Keyboard,
    Mouse,
    Media,
    Windows,
    Power,
    Hypershift,
    Disable,
}

impl RemapKind {
    const ALL: [RemapKind; 8] = [RemapKind::Default, RemapKind::Keyboard, RemapKind::Mouse, RemapKind::Media, RemapKind::Windows, RemapKind::Power, RemapKind::Hypershift, RemapKind::Disable];
    fn name(self) -> &'static str {
        match self {
            RemapKind::Default => "Default",
            RemapKind::Keyboard => "Keyboard function",
            RemapKind::Mouse => "Mouse function",
            RemapKind::Media => "Multimedia",
            RemapKind::Windows => "Windows shortcut",
            RemapKind::Power => "Power",
            RemapKind::Hypershift => "Razer Hypershift",
            RemapKind::Disable => "Disable",
        }
    }
    fn desc(self) -> &'static str {
        match self {
            RemapKind::Default => "what's printed on the key",
            RemapKind::Keyboard => "any key + modifiers, turbo",
            RemapKind::Mouse => "clicks, side buttons, scroll",
            RemapKind::Media => "play, volume, tracks",
            RemapKind::Windows => "screenshot, Game Bar",
            RemapKind::Power => "sleep, wake",
            RemapKind::Hypershift => "hold for the 2nd layer",
            RemapKind::Disable => "key does nothing",
        }
    }
}

/// Short badge for a remapped key (None = does what's printed on it).
fn fn_badge(id: u8, f: KeyFn) -> Option<(String, Color32)> {
    Some(match f {
        KeyFn::Key { hid, mods } if Some(hid) == keymap::default_hid(id) && mods == 0 => return None,
        KeyFn::Key { hid, mods } => (format!("{}{}", if mods != 0 { "+" } else { "" }, keymap::hid_name(hid)), ACC2),
        KeyFn::Turbo { hid, .. } => (format!("T·{}", keymap::hid_name(hid)), ACC2),
        KeyFn::Disabled => ("off".into(), BAD),
        KeyFn::Mouse(b) => (["", "L", "R", "Mid", "M4", "M5", "", "", "", "▲", "▼"].get(b as usize).copied().unwrap_or("M").to_string(), INFO),
        KeyFn::DoubleClick => ("2×".into(), INFO),
        KeyFn::Media(m) => (
            match m {
                205 => "⏯",
                181 => "⏭",
                182 => "⏮",
                183 => "⏹",
                233 => "Vol+",
                234 => "Vol−",
                226 => "Mute",
                111 => "☀+",
                112 => "☀−",
                _ => "♪",
            }
            .into(),
            WARN,
        ),
        KeyFn::WinShortcut(_) => ("Win".into(), WARN),
        KeyFn::Power(_) => ("Pwr".into(), WARN),
        KeyFn::Hypershift => ("HS".into(), Color32::from_rgb(0xf9, 0x73, 0x16)),
        KeyFn::Other(t) => (format!("#{t}"), DIM),
    })
}

fn fn_long(f: KeyFn) -> String {
    let mods = |m: u8| {
        let mut s = String::new();
        for (bit, n) in [(1u8, "Ctrl+"), (2, "Shift+"), (4, "Alt+"), (8, "Win+")] {
            if m & bit != 0 {
                s.push_str(n);
            }
        }
        s
    };
    match f {
        KeyFn::Key { hid, mods: m } => format!("{}{}", mods(m), keymap::hid_name(hid)),
        KeyFn::Turbo { hid, mods: m, interval_ms } => format!("turbo {}{} ({}/s)", mods(m), keymap::hid_name(hid), 1000 / interval_ms.max(1)),
        KeyFn::Disabled => "off".into(),
        KeyFn::Mouse(b) => d::name_of(&d::MOUSE_BUTTONS, b).to_lowercase(),
        KeyFn::DoubleClick => "double click".into(),
        KeyFn::Media(m) => d::name_of(&d::MEDIA_KEYS, m).to_lowercase(),
        KeyFn::WinShortcut(w) => d::name_of(&d::WIN_SHORTCUTS, w).to_string(),
        KeyFn::Power(x) => d::name_of(&d::POWER_KEYS, x).to_lowercase(),
        KeyFn::Hypershift => "Hypershift".into(),
        KeyFn::Other(t) => format!("type {t}"),
    }
}
