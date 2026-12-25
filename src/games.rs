//! Per-game mouse profiles: DPI stage and polling rate while a chosen program is in the foreground.
//!
//! DPI is changed live (storage byte 0 of `04:05`), so the mouse's saved stages stay as they are.
//! The polling-rate command has no known live form, so it is only sent when the rate really differs.

use crate::device::{self as d, DpiStages};
use crate::proto::{cmd, transact};
use anyhow::{Result, anyhow};
use hidapi::HidDevice;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GameProfile {
    /// Program file name, e.g. `game.exe`
    pub exe: String,
    pub on: bool,
    /// 1-based DPI stage. None = leave the DPI alone.
    pub stage: Option<u8>,
    /// Hz. None = leave the polling rate alone.
    pub polling: Option<u16>,
}

pub fn find<'a>(list: &'a [GameProfile], exe: &str) -> Option<&'a GameProfile> {
    list.iter().find(|g| g.on && !g.exe.is_empty() && g.exe.eq_ignore_ascii_case(exe) && (g.stage.is_some() || g.polling.is_some()))
}

/// Turns what someone typed (a path, a name without .exe) into a program file name.
pub fn clean_exe(s: &str) -> Option<String> {
    let n = s.trim().trim_matches('"').rsplit(['\\', '/']).next()?.trim();
    if n.is_empty() {
        return None;
    }
    Some(if n.to_ascii_lowercase().ends_with(".exe") { n.to_string() } else { format!("{n}.exe") })
}

// ---------------------------------------------------------------- switching

/// The mouse settings a game profile touches.
pub trait LiveMouse {
    fn stages(&self) -> Result<DpiStages>;
    fn dpi(&self) -> Result<(u16, u16)>;
    /// Live only, not saved
    fn set_dpi(&mut self, v: (u16, u16)) -> Result<()>;
    /// Saves to the mouse
    fn set_stages(&mut self, s: &DpiStages) -> Result<()>;
    fn polling(&self) -> Result<u16>;
    fn set_polling(&mut self, hz: u16) -> Result<()>;
}

fn live_dpi_args((x, y): (u16, u16)) -> [u8; 7] {
    let ([a, b], [c, e]) = (x.to_be_bytes(), y.to_be_bytes());
    [0, a, b, c, e, 0, 0]
}

impl LiveMouse for &HidDevice {
    fn stages(&self) -> Result<DpiStages> {
        d::mouse_get_stages(self)
    }
    fn dpi(&self) -> Result<(u16, u16)> {
        let r = transact(self, cmd(7, 0x04, 0x85), &[0], None)?;
        let a = r.args();
        Ok((u16::from_be_bytes([a[1], a[2]]), u16::from_be_bytes([a[3], a[4]])))
    }
    fn set_dpi(&mut self, v: (u16, u16)) -> Result<()> {
        transact(self, cmd(7, 0x04, 0x05), &live_dpi_args(v), None).map(|_| ())
    }
    fn set_stages(&mut self, s: &DpiStages) -> Result<()> {
        d::mouse_set_stages(self, s)
    }
    fn polling(&self) -> Result<u16> {
        d::mouse_get_polling(self)
    }
    fn set_polling(&mut self, hz: u16) -> Result<()> {
        // A profile made for the dongle gets the fastest rate the cable allows.
        let hz = d::mouse_rates(d::mouse_is_wired(self)).iter().find(|r| r.0 <= hz).map_or(125, |r| r.0);
        if self.polling()? == hz {
            return Ok(());
        }
        d::mouse_set_polling(self, hz)
    }
}

/// The desktop settings to go back to.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct Base {
    dpi: (u16, u16),
    active: u8,
    polling: u16,
}

/// Remembers the desktop settings while a game profile is active.
pub struct Switcher {
    base: Option<Base>,
    /// Copy on disk, so a crash or power loss mid-game doesn't leave the game's settings behind.
    file: Option<std::path::PathBuf>,
}

impl Switcher {
    pub fn new(demo: bool) -> Self {
        let file = (!demo).then(|| crate::config::path().with_file_name("game_restore.json"));
        Self::with_file(file)
    }
    fn with_file(file: Option<std::path::PathBuf>) -> Self {
        let base = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| serde_json::from_str(&s).ok());
        Self { base, file }
    }
    /// Keep the desktop settings on disk too. Without that copy nothing may be changed.
    fn set_base(&mut self, b: Option<Base>) -> Result<()> {
        if let Some(f) = &self.file {
            let saved = match &b {
                Some(b) => crate::config::write_atomic(f, &serde_json::to_string(b)?),
                // If it can't be deleted, emptying it also stops it being restored again.
                None => match std::fs::remove_file(f) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::fs::write(f, ""),
                    _ => Ok(()),
                },
            };
            if let Err(e) = saved {
                // The tray has no window to show this in. Once is enough: the switch is retried.
                static TOLD: std::sync::Once = std::sync::Once::new();
                if !cfg!(test) {
                    TOLD.call_once(|| crate::state::toast("RazerLite game profiles paused", "Couldn't save your desktop mouse settings, so they weren't changed."));
                }
                return Err(anyhow!("couldn't update {}: {e}", f.display()));
            }
        }
        self.base = b;
        Ok(())
    }

    /// Switch to a game's settings, or back to the desktop ones (None). Only writes what differs.
    /// After an error, call it again with the same target.
    pub fn apply(&mut self, mut m: impl LiveMouse, target: Option<&GameProfile>) -> Result<()> {
        let base = match (&self.base, target) {
            (Some(b), _) => b.clone(),
            (None, None) => return Ok(()),
            (None, Some(_)) => {
                let b = Base { dpi: m.dpi()?, active: m.stages()?.active, polling: m.polling()? };
                self.set_base(Some(b.clone()))?;
                b
            }
        };
        let stages = m.stages()?;
        if target.is_none() && stages.active != base.active && (1..=stages.stages.len()).contains(&(base.active as usize)) {
            // The DPI button was used in the game: put the desktop stage back.
            m.set_stages(&DpiStages { active: base.active, ..stages.clone() })?;
        }
        let dpi = match target.and_then(|t| t.stage) {
            Some(n) => *stages.stages.get((n as usize).wrapping_sub(1)).ok_or_else(|| anyhow!("the mouse has no DPI stage {n}"))?,
            None => base.dpi,
        };
        let hz = target.and_then(|t| t.polling).unwrap_or(base.polling);
        // Polling first: a missing stage shouldn't matter to it, but a failed write should be retried whole.
        if m.polling()? != hz {
            m.set_polling(hz)?;
        }
        if m.dpi()? != dpi {
            m.set_dpi(dpi)?;
        }
        if target.is_none() {
            self.set_base(None)?;
        }
        Ok(())
    }

    /// Settings are still changed from a previous run.
    pub fn pending(&self) -> bool {
        self.base.is_some()
    }
}

// ---------------------------------------------------------------- programs

fn processes(mut f: impl FnMut(u32, String)) {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            f(e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n]));
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
}

/// Process behind a window. A program that stops responding for a few seconds is covered by a
/// "ghost" window of dwm.exe: look through it, or a stuttering game would count as left.
fn window_pid(hwnd: windows_sys::Win32::Foundation::HWND) -> u32 {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    // Exported by user32 but in no header, so looked up by name.
    static REAL: std::sync::OnceLock<Option<unsafe extern "system" fn(HWND) -> HWND>> = std::sync::OnceLock::new();
    let real = REAL.get_or_init(|| unsafe {
        let user32 = GetModuleHandleW(windows_sys::core::w!("user32.dll"));
        GetProcAddress(user32, c"HungWindowFromGhostWindow".as_ptr().cast()).map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(HWND) -> HWND>(f))
    });
    let hung = real.map_or(std::ptr::null_mut(), |f| unsafe { f(hwnd) });
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(if hung.is_null() { hwnd } else { hung }, &mut pid) };
    pid
}

/// File name of the program in the foreground. Uses the process list, so it also works for
/// games that don't let other programs open them.
pub fn foreground_exe() -> Option<String> {
    let pid = window_pid(unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() });
    let mut name = None;
    if pid != 0 {
        processes(|p, n| {
            if p == pid {
                name = Some(n);
            }
        });
    }
    name
}

/// Programs with a visible titled window: (file name, window title), sorted, ours left out.
pub fn running_apps() -> Vec<(String, String)> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn cb(hwnd: HWND, lp: isize) -> i32 {
        let out = unsafe { &mut *(lp as *mut Vec<(u32, String)>) };
        let mut buf = [0u16; 128];
        unsafe {
            if IsWindowVisible(hwnd) != 0 && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0 {
                let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                if n > 0 {
                    out.push((window_pid(hwnd), String::from_utf16_lossy(&buf[..n as usize])));
                }
            }
        }
        1
    }
    let mut wins: Vec<(u32, String)> = Vec::new();
    unsafe { EnumWindows(Some(cb), &mut wins as *mut _ as isize) };
    let mut names = std::collections::HashMap::new();
    processes(|p, n| {
        names.insert(p, n);
    });
    let hidden = ["razerlite.exe", "explorer.exe", "textinputhost.exe", "applicationframehost.exe", "systemsettings.exe", "shellexperiencehost.exe"];
    let mut v: Vec<(String, String)> = wins.into_iter().filter_map(|(p, title)| names.get(&p).map(|n| (n.clone(), title))).filter(|(n, _)| !hidden.contains(&n.to_lowercase().as_str())).collect();
    v.sort_by_key(|x| x.0.to_lowercase());
    v.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake {
        stages: DpiStages,
        dpi: (u16, u16),
        polling: u16,
        fail: bool,
        log: RefCell<Vec<String>>,
    }
    impl LiveMouse for &mut Fake {
        fn stages(&self) -> Result<DpiStages> {
            Ok(self.stages.clone())
        }
        fn dpi(&self) -> Result<(u16, u16)> {
            Ok(self.dpi)
        }
        fn set_dpi(&mut self, v: (u16, u16)) -> Result<()> {
            if self.fail {
                return Err(anyhow!("asleep"));
            }
            self.log.borrow_mut().push(format!("dpi {}", v.0));
            self.dpi = v;
            Ok(())
        }
        fn set_stages(&mut self, s: &DpiStages) -> Result<()> {
            self.log.borrow_mut().push(format!("stage {}", s.active));
            self.stages = s.clone();
            self.dpi = s.stages[s.active as usize - 1];
            Ok(())
        }
        fn polling(&self) -> Result<u16> {
            Ok(self.polling)
        }
        fn set_polling(&mut self, hz: u16) -> Result<()> {
            self.log.borrow_mut().push(format!("hz {hz}"));
            self.polling = hz;
            Ok(())
        }
    }
    fn fake() -> Fake {
        Fake { stages: DpiStages { active: 2, stages: vec![(400, 400), (800, 800), (1600, 1600)] }, dpi: (800, 800), polling: 1000, fail: false, log: Default::default() }
    }
    fn game(stage: Option<u8>, polling: Option<u16>) -> GameProfile {
        GameProfile { exe: "Game.exe".into(), on: true, stage, polling }
    }

    #[test]
    fn switches_and_restores_with_few_writes() {
        let (mut m, mut s) = (fake(), Switcher { base: None, file: None });
        s.apply(&mut m, None).unwrap();
        assert!(m.log.borrow().is_empty(), "nothing to do on the desktop");
        s.apply(&mut m, Some(&game(Some(3), Some(4000)))).unwrap();
        s.apply(&mut m, Some(&game(Some(3), Some(4000)))).unwrap();
        s.apply(&mut m, Some(&game(None, Some(4000)))).unwrap(); // straight into another game
        s.apply(&mut m, None).unwrap();
        s.apply(&mut m, None).unwrap();
        assert_eq!(*m.log.borrow(), ["hz 4000", "dpi 1600", "dpi 800", "hz 1000"]);
        assert!(!s.pending());
    }

    #[test]
    fn dpi_button_in_game_is_undone() {
        let (mut m, mut s) = (fake(), Switcher { base: None, file: None });
        s.apply(&mut m, Some(&game(Some(1), None))).unwrap();
        m.stages.active = 3;
        m.dpi = (1600, 1600);
        s.apply(&mut m, None).unwrap();
        assert_eq!((m.dpi, m.stages.active), ((800, 800), 2));
    }

    #[test]
    fn a_failed_switch_can_be_retried() {
        let (mut m, mut s) = (fake(), Switcher { base: None, file: None });
        m.fail = true;
        assert!(s.apply(&mut m, Some(&game(Some(1), Some(500)))).is_err());
        m.fail = false;
        s.apply(&mut m, Some(&game(Some(1), Some(500)))).unwrap();
        s.apply(&mut m, None).unwrap();
        assert_eq!((m.dpi, m.polling), ((800, 800), 1000), "the desktop values, not the half-switched ones");
        assert!(s.apply(&mut m, Some(&game(Some(5), None))).is_err(), "no such stage");
    }

    #[test]
    fn restore_survives_a_crash() {
        let f = std::env::temp_dir().join(format!("razerlite-test-restore-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let mut m = fake();
        let mut s = Switcher::with_file(Some(f.clone()));
        s.apply(&mut m, Some(&game(Some(1), Some(500)))).unwrap();
        drop(s);
        let mut s = Switcher::with_file(Some(f.clone()));
        assert!(s.pending());
        s.apply(&mut m, None).unwrap();
        assert_eq!((m.dpi, m.polling), ((800, 800), 1000));
        assert!(!f.exists());
    }

    #[test]
    fn nothing_changes_without_a_restore_file() {
        // A directory where the file should be: it can't be written.
        let dir = std::env::temp_dir().join(format!("razerlite-test-norestore-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("in-the-way")).unwrap();
        let (mut m, mut s) = (fake(), Switcher::with_file(Some(dir.clone())));
        assert!(s.apply(&mut m, Some(&game(Some(1), Some(500)))).is_err());
        assert!(m.log.borrow().is_empty() && !s.pending(), "no writes to the mouse");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn live_dpi_uses_the_volatile_store() {
        // Same layout as freenapse's set_dpi_xy, with storage 0 instead of 1.
        assert_eq!(live_dpi_args((1600, 800)), [0, 0x06, 0x40, 0x03, 0x20, 0, 0]);
    }

    #[test]
    fn matches_by_file_name() {
        let mut l = vec![game(Some(1), None), game(None, None)];
        assert!(find(&l, "GAME.EXE").is_some());
        assert!(find(&l, "game2.exe").is_none());
        l[0].on = false;
        assert!(find(&l, "game.exe").is_none(), "off, and the other one changes nothing");
        assert_eq!(clean_exe(r#""C:\Games\Foo Bar\foo.exe""#).as_deref(), Some("foo.exe"));
        assert_eq!(clean_exe("foo").as_deref(), Some("foo.exe"));
        assert_eq!(clean_exe("  "), None);
    }
}
