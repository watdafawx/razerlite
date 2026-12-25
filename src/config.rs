//! App settings and macros, stored in %APPDATA%\RazerLite\config.json.
//! "Start with Windows" lives in the registry instead (HKCU Run key).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum MacroStep {
    Down(String),
    Up(String),
    Delay(u32),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Macro {
    /// Set when a mouse button is first bound to it (0 = never bound)
    #[serde(default)]
    pub id: u32,
    pub name: String,
    pub steps: Vec<MacroStep>,
    /// 0 = recorded delays, 1 = fixed 20 ms, 2 = none
    pub delay_mode: u8,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub close_to_tray: bool,
    pub low_battery_toast: bool,
    /// Extra opt-in battery levels (%) that each get one notification on the way down.
    pub battery_levels: Vec<u8>,
    /// Notify when the mouse finishes charging.
    pub full_charge_toast: bool,
    /// Software lighting layers (bottom first), streamed by the tray app.
    pub layers: Vec<crate::lighting::Layer>,
    pub layers_on: bool,
    /// Install new GitHub releases automatically (checked at start and every 12 h).
    pub auto_update: bool,
    pub macros: Vec<Macro>,
    /// Which macro each carrier key (F13–F24) plays. The mouse buttons send those keys.
    pub mouse_macros: Vec<crate::macros::MacroBind>,
    /// Mouse settings per game
    pub games: Vec<crate::games::GameProfile>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            low_battery_toast: true,
            battery_levels: Vec::new(),
            full_charge_toast: false,
            layers: Vec::new(),
            layers_on: false,
            auto_update: true,
            macros: Vec::new(),
            mouse_macros: Vec::new(),
            games: Vec::new(),
        }
    }
}

/// Set by `--demo`: demo button and macro assignments must not end up in the real config.
pub static DEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("RazerLite").join(if DEMO.load(std::sync::atomic::Ordering::Relaxed) { "config.demo.json" } else { "config.json" })
}

impl Config {
    pub fn load() -> Self {
        std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        let p = path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
        }
    }
}

// ---------------------------------------------------------------- autostart

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "RazerLite";

pub fn autostart_enabled() -> bool {
    let hk = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    hk.open_subkey(RUN_KEY).and_then(|k| k.get_value::<String, _>(RUN_NAME)).is_ok()
}

pub fn set_autostart(on: bool) -> std::io::Result<()> {
    let hk = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let (key, _) = hk.create_subkey(RUN_KEY)?;
    if on {
        let exe = std::env::current_exe()?;
        key.set_value(RUN_NAME, &format!("\"{}\" --tray", exe.display()))
    } else {
        match key.delete_value(RUN_NAME) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
}
