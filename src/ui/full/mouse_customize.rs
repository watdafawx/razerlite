//! Mouse tab > Customize: what each button does, on the Standard and Hypershift layer.

use super::{list_row, two_panels};
use crate::config::Config;
use crate::device as d;
use crate::keymap;
use crate::macros::{self, Play};
use crate::mouse_buttons::{self as mb, BtnFn};
use crate::state::{Job, MouseState};
use crate::ui::App;
use crate::ui::theme::*;
use crate::ui::widgets::*;
use egui::{Align2, Color32, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

/// Callout boxes: (button code, right side, row, point on the mouse as a fraction of its size)
const CALLOUTS: [(u8, bool, f32, (f32, f32)); 8] = [
    (1, false, -1.4, (0.25, 0.2)),
    (5, false, 0.0, (0.06, 0.42)),
    (4, false, 1.4, (0.06, 0.55)),
    (9, true, -2.0, (0.5, 0.1)),
    (3, true, -1.0, (0.5, 0.15)),
    (10, true, 0.0, (0.5, 0.2)),
    (2, true, 1.0, (0.78, 0.3)),
    (mb::DPI_BUTTON, true, 2.0, (0.6, 0.85)),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Default,
    Mouse,
    Keyboard,
    Dpi,
    Media,
    Power,
    Macro,
    Hypershift,
    Disable,
}

impl Kind {
    const ALL: [Kind; 9] = [Kind::Default, Kind::Mouse, Kind::Keyboard, Kind::Dpi, Kind::Media, Kind::Power, Kind::Macro, Kind::Hypershift, Kind::Disable];
    fn text(self) -> (&'static str, &'static str) {
        match self {
            Kind::Default => ("Default", "what the button does out of the box"),
            Kind::Mouse => ("Mouse function", "clicks, side buttons, scroll, turbo"),
            Kind::Keyboard => ("Keyboard function", "any key + modifiers, turbo"),
            Kind::Dpi => ("Sensitivity", "DPI stages, DPI while held"),
            Kind::Media => ("Multimedia", "play, volume, tracks"),
            Kind::Power => ("Power", "sleep, wake"),
            Kind::Macro => ("Macro", "needs the tray app running"),
            Kind::Hypershift => ("Razer Hypershift", "hold for the 2nd layer"),
            Kind::Disable => ("Disable", "button does nothing"),
        }
    }
}

const DPI_ACTIONS: [(&str, BtnFn); 3] = [("Cycle stages", BtnFn::DpiCycle), ("Next stage", BtnFn::DpiUp), ("Previous stage", BtnFn::DpiDown)];

/// State of the Customize controls.
pub struct MouseRemap {
    sel: u8,
    layer: u8,
    kind: Kind,
    /// 0 = double click
    mouse: u8,
    hid: u8,
    mods: u8,
    turbo: bool,
    rate: u8,
    dpi: BtnFn,
    hold_dpi: u16,
    media: u16,
    power: u8,
    macro_idx: usize,
    play: Play,
    times: u8,
    confirm_reset: bool,
    /// What the buttons read like once the last save has landed; then unused macro slots go.
    tidy: Option<mb::Table>,
    /// What the controls were last loaded from
    loaded: Option<(u8, u8, BtnFn)>,
}

impl Default for MouseRemap {
    fn default() -> Self {
        Self {
            sel: 4,
            layer: mb::STANDARD,
            kind: Kind::Default,
            mouse: 1,
            hid: 4,
            mods: 0,
            turbo: false,
            rate: 10,
            dpi: BtnFn::DpiCycle,
            hold_dpi: 400,
            media: 205,
            power: 130,
            macro_idx: 0,
            play: Play::Times(1),
            times: 1,
            confirm_reset: false,
            tidy: None,
            loaded: None,
        }
    }
}

impl MouseRemap {
    /// Point the controls at what the selected button does now.
    fn load(&mut self, cfg: &Config, f: BtnFn) {
        let now = Some((self.sel, self.layer, f));
        if self.loaded == now {
            return;
        }
        self.loaded = now;
        self.turbo = false;
        let rate = |ms: u16| (1000 / ms.max(1)).clamp(1, 50) as u8;
        self.kind = match f {
            f if Some(f) == mb::button(self.sel).map(|b| b.default) => Kind::Default,
            f if macros::lookup(cfg, f).is_some() => {
                let (b, m) = macros::lookup(cfg, f).unwrap();
                self.macro_idx = m.and_then(|m| cfg.macros.iter().position(|x| x.id == m.id)).unwrap_or(0);
                self.play = b.play;
                if let Play::Times(n) = b.play {
                    self.times = n;
                }
                Kind::Macro
            }
            BtnFn::Disabled => Kind::Disable,
            BtnFn::Mouse(b) => {
                self.mouse = b;
                Kind::Mouse
            }
            BtnFn::DoubleClick => {
                self.mouse = 0;
                Kind::Mouse
            }
            BtnFn::TurboMouse { button, interval_ms } => {
                (self.mouse, self.turbo, self.rate) = (button, true, rate(interval_ms));
                Kind::Mouse
            }
            BtnFn::Key { hid, mods } => {
                (self.hid, self.mods) = (hid, mods);
                Kind::Keyboard
            }
            BtnFn::TurboKey { hid, mods, interval_ms } => {
                (self.hid, self.mods, self.turbo, self.rate) = (hid, mods, true, rate(interval_ms));
                Kind::Keyboard
            }
            BtnFn::Media(m) => {
                self.media = m;
                Kind::Media
            }
            BtnFn::Power(p) => {
                self.power = p;
                Kind::Power
            }
            BtnFn::DpiHold(v) => {
                self.hold_dpi = v;
                self.dpi = f;
                Kind::Dpi
            }
            BtnFn::DpiUp | BtnFn::DpiDown | BtnFn::DpiCycle | BtnFn::DpiStage(_) => {
                self.dpi = f;
                Kind::Dpi
            }
            BtnFn::Hypershift => Kind::Hypershift,
            // Not something the controls can show: saving would replace it.
            BtnFn::Other(_) => Kind::Default,
        };
    }

    fn play_mode(&self) -> Play {
        match self.play {
            Play::Times(_) => Play::Times(self.times.max(1)),
            p => p,
        }
    }

    /// The function the controls describe. None for macros, which need a slot first.
    fn target(&self) -> Option<BtnFn> {
        let interval_ms = 1000 / self.rate.max(1) as u16;
        Some(match self.kind {
            Kind::Default => mb::button(self.sel)?.default,
            Kind::Mouse if self.mouse == 0 => BtnFn::DoubleClick,
            Kind::Mouse if self.turbo => BtnFn::TurboMouse { button: self.mouse, interval_ms },
            Kind::Mouse => BtnFn::Mouse(self.mouse),
            Kind::Keyboard if self.turbo => BtnFn::TurboKey { hid: self.hid, mods: self.mods, interval_ms },
            Kind::Keyboard => BtnFn::Key { hid: self.hid, mods: self.mods },
            Kind::Dpi if matches!(self.dpi, BtnFn::DpiHold(_)) => BtnFn::DpiHold(self.hold_dpi),
            Kind::Dpi => self.dpi,
            Kind::Media => BtnFn::Media(self.media),
            Kind::Power => BtnFn::Power(self.power),
            Kind::Hypershift => BtnFn::Hypershift,
            Kind::Disable => BtnFn::Disabled,
            Kind::Macro => return None,
        })
    }
}

/// A button function in words.
fn fn_text(cfg: &Config, f: BtnFn) -> String {
    if let Some((b, m)) = macros::lookup(cfg, f) {
        let name = m.map(|m| m.name.as_str()).unwrap_or("deleted, plays nothing");
        return match b.play {
            Play::Times(0 | 1) => format!("Macro: {name}"),
            Play::Times(n) => format!("Macro: {name} ({n}×)"),
            Play::Held => format!("Macro: {name} (held)"),
            Play::Toggle => format!("Macro: {name} (toggle)"),
        };
    }
    let combo = |hid: u8, mods: u8| {
        let m: String = [(1u8, "Ctrl+"), (2, "Shift+"), (4, "Alt+"), (8, "Win+")].iter().filter(|(b, _)| mods & b != 0).map(|x| x.1).collect();
        format!("{m}{}", mb::key_name(hid))
    };
    match f {
        BtnFn::Disabled => "Disabled".into(),
        BtnFn::Mouse(b) => d::name_of(&d::MOUSE_BUTTONS, b).into(),
        BtnFn::DoubleClick => "Double click".into(),
        BtnFn::TurboMouse { button, interval_ms } => format!("Turbo {} ({}/s)", d::name_of(&d::MOUSE_BUTTONS, button).to_lowercase(), 1000 / interval_ms.max(1)),
        BtnFn::Key { hid, mods } => combo(hid, mods),
        BtnFn::TurboKey { hid, mods, interval_ms } => format!("Turbo {} ({}/s)", combo(hid, mods), 1000 / interval_ms.max(1)),
        BtnFn::Media(m) => d::name_of(&d::MEDIA_KEYS, m).into(),
        BtnFn::Power(p) => d::name_of(&d::POWER_KEYS, p).into(),
        BtnFn::DpiUp => "Next DPI stage".into(),
        BtnFn::DpiDown => "Previous DPI stage".into(),
        BtnFn::DpiCycle => "Cycle DPI stages".into(),
        BtnFn::DpiStage(n) => format!("DPI stage {n}"),
        BtnFn::DpiHold(v) => format!("{v} DPI while held"),
        BtnFn::Hypershift => "Hypershift".into(),
        BtnFn::Other(r) => format!("Unknown (type {:#04x})", r[0]),
    }
}

impl App {
    /// The mouse with a clickable box per button.
    pub(super) fn mouse_callouts(&mut self, ui: &mut Ui, stage: Rect, mouse: Rect, m: &MouseState) {
        let p = ui.painter().clone();
        let (w, h) = (224.0f32.min(stage.width() / 2.0 - mouse.width() / 2.0 - 60.0), 40.0);
        for (code, right, row, (fx, fy)) in CALLOUTS {
            let Some(b) = mb::button(code) else { continue };
            let f = m.buttons.as_ref().and_then(|t| t.get(&(code, self.mouse_remap.layer))).copied();
            let cy = stage.center().y - 8.0 + row * 48.0;
            let x = if right { mouse.max.x + 56.0 } else { mouse.min.x - 56.0 - w };
            let r = Rect::from_min_size(pos2(x, cy - h / 2.0), vec2(w, h));
            let resp = ui.interact(r, ui.scope_id().with(("mouse_btn", code)), Sense::click());
            let on = self.mouse_remap.sel == code;
            let line = if on { ACC } else { Color32::from_rgb(0x55, 0x58, 0x5e) };
            let dot = mouse.min + mouse.size() * vec2(fx, fy);
            p.line_segment([if right { r.left_center() } else { r.right_center() }, dot], Stroke::new(1.0, line));
            p.circle_filled(dot, 3.0, line);
            let fill = if on {
                Color32::from_rgb(0x24, 0x3d, 0x1d)
            } else if resp.hovered() {
                RAISED
            } else {
                SURF
            };
            p.rect(r, 6, fill, Stroke::new(1.0, if on { ACC } else { BD }), StrokeKind::Inside);
            p.text(r.min + vec2(12.0, 5.0), Align2::LEFT_TOP, b.name, font(11.0), MUT);
            let (t, col) = match f {
                Some(f) => (fn_text(&self.cfg, f), if f == b.default { TXT } else { ACC2 }),
                None => ("not read".into(), DIM),
            };
            let g = p.with_clip_rect(r.shrink(4.0));
            g.text(pos2(r.min.x + 12.0, r.max.y - 5.0), Align2::LEFT_BOTTOM, t, font_sb(13.0), col);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.mouse_remap.sel = code;
            }
        }
    }

    pub(super) fn mouse_customize(&mut self, ui: &mut Ui, m: &MouseState) {
        let Some(table) = &m.buttons else {
            super::centered(ui, 1000.0, |ui| {
                panel(ui, "Buttons", |ui| {
                    hint(ui, "The button assignments couldn't be read. Move the mouse to wake it up, then try again.");
                    if secondary(ui, "Reload devices", !self.snap.busy).clicked() {
                        self.send(Job::Refresh);
                    }
                });
            });
            return;
        };
        let (sel, layer) = (self.mouse_remap.sel, self.mouse_remap.layer);
        let cur = table.get(&(sel, layer)).copied().unwrap_or(BtnFn::Disabled);
        let mut rm = std::mem::take(&mut self.mouse_remap);
        rm.load(&self.cfg, cur);
        if rm.tidy.as_ref() == Some(table) {
            rm.tidy = None;
            if macros::drop_unused(&mut self.cfg, table) {
                self.cfg.save();
            }
        }
        two_panels(ui, |ui, ui2| {
            let name = mb::button(sel).map(|b| b.name).unwrap_or("");
            panel(ui, &format!("{name}{}", if layer == mb::HYPERSHIFT { "  ·  Hypershift" } else { "" }), |ui| {
                hint(ui, "Pick what it does. Saved on the mouse, works without the app (except macros).");
                ui.add_space(4.0);
                for k in Kind::ALL {
                    if k == Kind::Hypershift && layer == mb::HYPERSHIFT {
                        continue; // you already hold it on this layer
                    }
                    let (name, desc) = k.text();
                    if list_row(ui, name, desc, rm.kind == k).clicked() {
                        rm.kind = k;
                    }
                    if rm.kind == k && !matches!(k, Kind::Default | Kind::Hypershift | Kind::Disable) {
                        ui.add_space(2.0);
                        ui.indent("mouse_opts", |ui| self.mouse_options(ui, &mut rm, m));
                        ui.add_space(6.0);
                    }
                }
                ui.add_space(8.0);
                let want = rm.target();
                // A macro is a plain F-key to the mouse, so any key stands in for it here.
                let safe = mb::keeps_left_click(sel, layer, want.unwrap_or(BtnFn::macro_carrier(0)), |b| table.get(&(b, mb::STANDARD)).copied());
                let changed = match want {
                    Some(f) => f != cur,
                    None => self.cfg.macros.get(rm.macro_idx).is_some_and(|x| macros::lookup(&self.cfg, cur).is_none_or(|(b, _)| b.macro_id != x.id || b.play != rm.play_mode())),
                };
                if !safe {
                    note(ui, mb::NO_LEFT_CLICK, WARN);
                }
                if primary(ui, "Save to mouse", safe && changed && !self.snap.busy).clicked() {
                    let f = match want {
                        Some(f) => Some(f),
                        None => macros::bind(&mut self.cfg, rm.macro_idx, rm.play_mode(), table).map(|slot| {
                            self.cfg.save();
                            BtnFn::macro_carrier(slot)
                        }),
                    };
                    if let Some(f) = f {
                        let mut after = table.clone();
                        after.insert((sel, layer), f);
                        rm.tidy = Some(after);
                        self.send(Job::MouseButton { button: sel, layer, f });
                    }
                }
                if rm.kind == Kind::Macro && changed && slots_full(&self.cfg, &rm, table) {
                    note(ui, "All 12 macro slots are in use. Take a macro off another button first.", WARN);
                }
            });
            let ui = ui2;
            panel(ui, "Layer", |ui| {
                hint(ui, "Hypershift: hold a button set to Hypershift for a second set of functions.");
                if let Some(i) = seg(ui, &["Standard", "Hypershift"], Some(layer as usize), true) {
                    rm.layer = i as u8;
                }
                if layer == mb::HYPERSHIFT && !mb::BUTTONS.iter().any(|b| table.get(&(b.code, mb::STANDARD)) == Some(&BtnFn::Hypershift)) {
                    note(ui, "No button is set to Hypershift yet, so this layer can't be reached. Set one on the Standard layer.", WARN);
                }
                ui.add_space(10.0);
                let changed: Vec<String> = mb::BUTTONS
                    .iter()
                    .filter_map(|b| {
                        let f = *table.get(&(b.code, layer))?;
                        (f != b.default).then(|| format!("{} → {}", b.name, fn_text(&self.cfg, f)))
                    })
                    .collect();
                ui.label(sb(format!("Changed buttons ({})", changed.len()), 13.0).color(FG));
                if changed.is_empty() {
                    hint(ui, "None on this layer.");
                }
                for s in &changed {
                    ui.label(RichText::new(s).color(TXT).size(12.5));
                }
            });
            ui.add_space(14.0);
            panel(ui, "Restore defaults", |ui| {
                hint(ui, "Every button back to normal, on both layers.");
                let all_default = *table == mb::default_table();
                ui.horizontal(|ui| {
                    if !rm.confirm_reset {
                        if secondary(ui, "Restore default buttons", !all_default && !self.snap.busy).clicked() {
                            rm.confirm_reset = true;
                        }
                    } else {
                        if primary(ui, "Restore all buttons", true).clicked() {
                            rm.tidy = Some(mb::default_table());
                            self.send(Job::MouseButtonsReset);
                            rm.confirm_reset = false;
                        }
                        if secondary(ui, "Cancel", true).clicked() {
                            rm.confirm_reset = false;
                        }
                    }
                });
            });
        });
        self.mouse_remap = rm;
    }

    fn mouse_options(&mut self, ui: &mut Ui, rm: &mut MouseRemap, m: &MouseState) {
        let turbo = |ui: &mut Ui, rm: &mut MouseRemap| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut rm.turbo, "Turbo (repeat while held)");
                if rm.turbo {
                    ui.add(egui::Slider::new(&mut rm.rate, 1..=50).suffix(" /s"));
                }
            });
        };
        match rm.kind {
            Kind::Mouse => {
                ui.horizontal_wrapped(|ui| {
                    for (name, code) in d::MOUSE_BUTTONS.iter().copied().chain(std::iter::once(("Double click", 0u8))) {
                        if chip(ui, name, rm.mouse == code).clicked() {
                            rm.mouse = code;
                        }
                    }
                });
                if rm.mouse != 0 {
                    turbo(ui, rm);
                }
            }
            Kind::Keyboard => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Sends").color(TXT));
                    egui::ComboBox::from_id_salt("mouse_key").selected_text(mb::key_name(rm.hid)).height(320.0).show_ui(ui, |ui| {
                        for id in keymap::all_ids() {
                            if let Some(h) = keymap::default_hid(id) {
                                ui.selectable_value(&mut rm.hid, h, keymap::label(id));
                            }
                        }
                    });
                    for (bit, name) in [(1u8, "Ctrl"), (2, "Shift"), (4, "Alt"), (8, "Win")] {
                        let mut on = rm.mods & bit != 0;
                        if ui.checkbox(&mut on, name).changed() {
                            rm.mods ^= bit;
                        }
                    }
                });
                turbo(ui, rm);
            }
            Kind::Dpi => {
                ui.horizontal_wrapped(|ui| {
                    for (name, f) in DPI_ACTIONS {
                        if chip(ui, name, rm.dpi == f).clicked() {
                            rm.dpi = f;
                        }
                    }
                    for (i, s) in m.stages.stages.iter().enumerate() {
                        let f = BtnFn::DpiStage(i as u8 + 1);
                        if chip(ui, &format!("Stage {} ({})", i + 1, s.0), rm.dpi == f).clicked() {
                            rm.dpi = f;
                        }
                    }
                    if chip(ui, "While held", matches!(rm.dpi, BtnFn::DpiHold(_))).clicked() {
                        rm.dpi = BtnFn::DpiHold(rm.hold_dpi);
                    }
                });
                if matches!(rm.dpi, BtnFn::DpiHold(_)) {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut rm.hold_dpi).range(100..=35000).speed(10).suffix(" DPI"));
                        hint(ui, "until you let go, e.g. for aiming");
                    });
                }
            }
            Kind::Media => {
                ui.horizontal_wrapped(|ui| {
                    for (name, code) in d::MEDIA_KEYS {
                        if chip(ui, name, rm.media == code).clicked() {
                            rm.media = code;
                        }
                    }
                });
            }
            Kind::Power => {
                ui.horizontal_wrapped(|ui| {
                    for (name, code) in d::POWER_KEYS {
                        if chip(ui, name, rm.power == code).clicked() {
                            rm.power = code;
                        }
                    }
                });
            }
            Kind::Macro => {
                if self.cfg.macros.is_empty() {
                    hint(ui, "No macros yet.");
                    if secondary(ui, "Go to Macros", true).clicked() {
                        self.tab = crate::ui::Tab::Macros;
                    }
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    let sel = self.cfg.macros.get(rm.macro_idx).map(|x| x.name.clone()).unwrap_or_default();
                    egui::ComboBox::from_id_salt("mouse_macro").width(180.0).selected_text(sel).show_ui(ui, |ui| {
                        for (i, x) in self.cfg.macros.iter().enumerate() {
                            ui.selectable_value(&mut rm.macro_idx, i, &x.name);
                        }
                    });
                    if matches!(rm.play, Play::Times(_)) {
                        ui.add(egui::DragValue::new(&mut rm.times).range(1..=100).suffix("×"));
                    }
                });
                let modes = [Play::Times(1), Play::Held, Play::Toggle];
                let cur = modes.iter().position(|p| std::mem::discriminant(p) == std::mem::discriminant(&rm.play));
                if let Some(i) = seg(ui, &["Play", "Repeat while held", "Toggle"], cur, false) {
                    rm.play = modes[i];
                }
                hint(ui, "The mouse has no macro memory. It sends an unused key (F13–F24) and RazerLite's tray app plays the macro. Without the tray app the button does nothing in most programs.");
            }
            _ => {}
        }
    }

    /// Names of the mouse buttons that play a macro.
    pub(super) fn macro_users(&self, id: u32) -> Vec<String> {
        let Some(t) = self.snap.mouse.as_ref().and_then(|m| m.buttons.as_ref()) else { return Vec::new() };
        let mut v = Vec::new();
        for b in &mb::BUTTONS {
            for (layer, suffix) in [(mb::STANDARD, ""), (mb::HYPERSHIFT, " (Hypershift)")] {
                if id != 0 && t.get(&(b.code, layer)).and_then(|f| macros::lookup(&self.cfg, *f)).is_some_and(|(x, _)| x.macro_id == id) {
                    v.push(format!("{}{suffix}", b.name));
                }
            }
        }
        v
    }
}

fn slots_full(cfg: &Config, rm: &MouseRemap, table: &mb::Table) -> bool {
    macros::bind(&mut cfg.clone(), rm.macro_idx, rm.play_mode(), table).is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loading a function into the controls and saving it again must not change it.
    #[test]
    fn controls_round_trip() {
        let cfg = Config::default();
        let fns = [
            BtnFn::Disabled,
            BtnFn::Mouse(2),
            BtnFn::DoubleClick,
            BtnFn::TurboMouse { button: 1, interval_ms: 100 },
            BtnFn::Key { hid: 6, mods: 5 },
            BtnFn::TurboKey { hid: 6, mods: 0, interval_ms: 50 },
            BtnFn::Media(233),
            BtnFn::Power(131),
            BtnFn::DpiUp,
            BtnFn::DpiDown,
            BtnFn::DpiCycle,
            BtnFn::DpiStage(4),
            BtnFn::DpiHold(650),
            BtnFn::Hypershift,
        ];
        for b in &mb::BUTTONS {
            for f in fns.into_iter().chain([b.default]) {
                let mut rm = MouseRemap { sel: b.code, ..Default::default() };
                rm.load(&cfg, f);
                assert_eq!(rm.target(), Some(f), "{}", b.name);
            }
        }
    }
}
