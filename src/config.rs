//! App settings and macros, stored in %APPDATA%\RazerLite\config.json.
//! "Start with Windows" lives in the registry instead (HKCU Run key).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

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
        let (cfg, warning) = Self::load_from(&path());
        if let Some(w) = warning {
            crate::tray::dlog(format!("config: {w}"));
            crate::state::toast("RazerLite settings problem", &w);
        }
        cfg
    }

    pub fn save(&self) {
        if let Err(e) = self.save_to(&path()) {
            crate::tray::dlog(format!("config: not saved: {e}"));
        }
    }

    /// A file that doesn't parse is backed up and salvaged; the warning is set when there's something new to tell.
    fn load_from(p: &Path) -> (Self, Option<String>) {
        let bytes = match read(p) {
            Ok(Some(b)) => b,
            Ok(None) => return (Self::default(), None),
            Err(e) => {
                UNREADABLE.lock().unwrap().push(p.to_path_buf());
                return (Self::default(), Some(format!("Couldn't read config.json ({e}). Changes won't be saved until it's readable and RazerLite is reopened.")));
            }
        };
        let e = match parse(&bytes) {
            Ok(c) => return (c, None),
            Err(e) => e,
        };
        let warning = match backup(p, &bytes) {
            Ok(Some(b)) => Some(format!("config.json was damaged ({e}). Recovered what it could; the original is in {}.", b.file_name().unwrap_or_default().to_string_lossy())),
            Ok(None) => None,
            Err(b) => Some(format!("config.json is damaged ({e}) and couldn't be backed up ({b}), so it won't be overwritten.")),
        };
        (salvage(&bytes), warning)
    }

    fn save_to(&self, p: &Path) -> io::Result<()> {
        if UNREADABLE.lock().unwrap().iter().any(|u| u == p) {
            return Err(io::Error::other("the file couldn't be read earlier"));
        }
        // Never replace a damaged file without keeping a copy of it.
        if let Some(old) = read(p)?
            && parse(&old).is_err()
        {
            backup(p, &old)?;
        }
        write_atomic(p, &serde_json::to_string_pretty(self)?)
    }
}

/// Write to a temp file and rename it over `p`, so readers never see half a file.
pub fn write_atomic(p: &Path, text: &str) -> io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let tmp = p.with_extension(format!("{}-{}.tmp", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let written = std::fs::File::create(&tmp).and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all())).and_then(|()| retry(|| std::fs::rename(&tmp, p)));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Files that exist but couldn't be read: saving over them would lose what's in them.
static UNREADABLE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Antivirus and indexers hold files for a moment; a few short waits get past that.
fn retry<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..4 {
        if let Ok(v) = f() {
            return Ok(v);
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    f()
}

/// None if there's no file, or nothing in it worth keeping.
fn read(p: &Path) -> io::Result<Option<Vec<u8>>> {
    retry(|| match std::fs::read(p) {
        Ok(b) => Ok((!b.trim_ascii().is_empty()).then_some(b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    })
}

/// Editors like Notepad may add a byte order mark.
fn without_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b)
}

fn parse(b: &[u8]) -> serde_json::Result<Config> {
    serde_json::from_slice(without_bom(b))
}

/// Copy a damaged file to `<name>.broken-N.json`. Older backups are never overwritten;
/// None if one of them already holds these bytes.
fn backup(p: &Path, bytes: &[u8]) -> io::Result<Option<PathBuf>> {
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    for n in 1u32.. {
        let b = p.with_file_name(format!("{stem}.broken-{n}.json"));
        match std::fs::File::create_new(&b) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
                    let _ = std::fs::remove_file(&b);
                    return Err(e);
                }
                return Ok(Some(b));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if std::fs::read(&b)? == bytes {
                    return Ok(None);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many backups"))
}

/// Keep every setting (and every macro, layer...) that still parses on its own.
/// Works on any field, because missing ones fall back to their defaults.
fn salvage(bytes: &[u8]) -> Config {
    let Ok(Value::Object(src)) = serde_json::from_slice::<Value>(without_bom(bytes)) else { return Config::default() };
    let fits = |key: &str, v: &Value| Config::deserialize(&json!({ key: v })).is_ok();
    let mut good = Map::new();
    for (key, v) in src {
        if fits(&key, &v) {
            good.insert(key, v);
        } else if let Value::Array(items) = v {
            let kept = Value::Array(items.into_iter().filter(|i| fits(&key, &json!([i]))).collect());
            if fits(&key, &kept) {
                good.insert(key, kept);
            }
        }
    }
    Config::deserialize(&Value::Object(good)).unwrap_or_default()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A private folder under %TEMP%, removed on drop. The real %APPDATA% is never touched.
    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("razerlite-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        fn config(&self) -> PathBuf {
            self.0.join("config.json")
        }
        fn names(&self) -> Vec<String> {
            let mut n: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            n.sort();
            n
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn with_macro(name: &str) -> Config {
        Config { macros: vec![Macro { id: 0, name: name.into(), steps: vec![MacroStep::Delay(5)], delay_mode: 0 }], ..Config::default() }
    }

    #[test]
    fn save_replaces_and_leaves_no_temp_files() {
        let d = Dir::new("save");
        let p = d.0.join("sub").join("config.json");
        with_macro("one").save_to(&p).unwrap();
        let first = std::fs::metadata(&p).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50)); // past the filesystem clock's ~16 ms step
        with_macro("two").save_to(&p).unwrap();
        // The lighting engine reloads on a new mtime.
        assert!(std::fs::metadata(&p).unwrap().modified().unwrap() > first);
        let (c, warning) = Config::load_from(&p);
        assert_eq!((c.macros[0].name.as_str(), warning), ("two", None));
        assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn missing_or_empty_file_is_just_defaults() {
        let d = Dir::new("missing");
        assert_eq!(Config::load_from(&d.config()).1, None);
        std::fs::write(d.config(), "\n").unwrap();
        assert_eq!(Config::load_from(&d.config()).1, None);
        assert_eq!(d.names(), ["config.json"]);
    }

    #[test]
    fn truncated_file_is_backed_up_once() {
        let d = Dir::new("truncated");
        std::fs::write(d.config(), r#"{"macros":[{"na"#).unwrap();
        let (c, warning) = Config::load_from(&d.config());
        assert!(c.macros.is_empty());
        assert!(warning.unwrap().contains("config.broken-1.json"));
        assert_eq!(Config::load_from(&d.config()).1, None);
        c.save_to(&d.config()).unwrap();
        assert_eq!(d.names(), ["config.broken-1.json", "config.json"]);
        assert_eq!(std::fs::read_to_string(d.0.join("config.broken-1.json")).unwrap(), r#"{"macros":[{"na"#);
    }

    #[test]
    fn older_backups_are_kept() {
        let d = Dir::new("older");
        for text in ["first {", "second {"] {
            std::fs::write(d.config(), text).unwrap();
            // Saving over a damaged file backs it up even if nothing loaded it.
            Config::default().save_to(&d.config()).unwrap();
        }
        assert_eq!(std::fs::read_to_string(d.0.join("config.broken-1.json")).unwrap(), "first {");
        assert_eq!(std::fs::read_to_string(d.0.join("config.broken-2.json")).unwrap(), "second {");
    }

    #[test]
    fn salvages_what_still_parses() {
        let d = Dir::new("salvage");
        let text = r#"{"close_to_tray":false,"low_battery_toast":"yes","battery_levels":[20,999,10],
            "macros":[{"name":"good","steps":[{"Delay":5}],"delay_mode":0},{"name":"bad"}]}"#;
        std::fs::write(d.config(), text).unwrap();
        let (c, warning) = Config::load_from(&d.config());
        assert!(warning.is_some());
        assert!(!c.close_to_tray);
        assert!(c.low_battery_toast);
        assert_eq!(c.battery_levels, [20, 10]);
        assert_eq!(c.macros, with_macro("good").macros);
    }

    #[test]
    fn byte_order_mark_is_fine() {
        let d = Dir::new("bom");
        std::fs::write(d.config(), "\u{feff}{\"close_to_tray\":false}").unwrap();
        let (c, warning) = Config::load_from(&d.config());
        assert_eq!((c.close_to_tray, warning), (false, None));
    }

    #[test]
    fn unreadable_file_is_never_overwritten() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = Dir::new("locked");
        with_macro("keep").save_to(&d.config()).unwrap();
        // Share mode 0: nobody else can open it.
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(d.config()).unwrap();
        let (c, warning) = Config::load_from(&d.config());
        assert!(warning.is_some());
        drop(lock);
        assert!(c.save_to(&d.config()).is_err());
        assert_eq!(parse(&std::fs::read(d.config()).unwrap()).unwrap().macros, with_macro("keep").macros);
    }
}
