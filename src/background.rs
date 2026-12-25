//! Tray-side services that need no window: macro playback and per-game profiles.
//!
//! One thread that sleeps until something happens: the config file changed, another window
//! came to the foreground, or Windows switched to the lock/UAC screen. The hooks are only
//! installed while there is a macro binding or a game profile that needs them.

use crate::config::Config;
use crate::games::{self, GameProfile};
use crate::macros;
use crate::state::{Job, Shared};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static TID: AtomicU32 = AtomicU32::new(0);
const WM_FOREGROUND: u32 = WM_APP + 1;
const WM_WINDOW_OPENING: u32 = WM_APP + 2;
/// wparam: 1 = the last game switch worked
const WM_GAME_DONE: u32 = WM_APP + 3;

/// Let quick alt-tabs settle before touching the mouse. Leaving waits longer than entering.
const ENTER_DELAY: Duration = Duration::from_millis(300);
const LEAVE_DELAY: Duration = Duration::from_secs(2);
const RETRY_DELAY: Duration = Duration::from_secs(3);
const MAX_RETRIES: u32 = 20;

fn post(msg: u32, w: usize) {
    let tid = TID.load(Ordering::Relaxed);
    if tid != 0 {
        unsafe { PostThreadMessageW(tid, msg, w, 0) };
    }
}

/// Our own window is about to open: go back to the desktop settings first, so it shows those.
pub fn window_opening() {
    post(WM_WINDOW_OPENING, 0);
}

/// Called by the device thread after a `Job::MouseGame`.
pub fn game_done(ok: bool) {
    post(WM_GAME_DONE, ok as usize);
}

pub fn spawn(shared: Arc<Shared>, demo: bool) {
    std::thread::Builder::new().name("background".into()).spawn(move || run(shared, demo)).ok();
}

unsafe extern "system" fn on_event(_h: HWINEVENTHOOK, event: u32, _w: HWND, _o: i32, _c: i32, _t: u32, _ms: u32) {
    if event == EVENT_SYSTEM_DESKTOPSWITCH {
        // Lock or UAC screen: the release of a held button would never arrive.
        macros::stop_all();
    } else {
        post(WM_FOREGROUND, 0);
    }
}

struct EventHook(HWINEVENTHOOK);

impl EventHook {
    fn new(event: u32) -> Self {
        Self(unsafe { SetWinEventHook(event, event, std::ptr::null_mut(), Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT) })
    }
}
impl Drop for EventHook {
    fn drop(&mut self) {
        unsafe { UnhookWinEvent(self.0) };
    }
}

/// None while the file is missing or half written; the old settings stay in use then.
fn read_config() -> Option<Config> {
    serde_json::from_str(&std::fs::read_to_string(crate::config::path()).ok()?).ok()
}

/// Which game settings are on the mouse, and when to change them. No I/O, so it can be tested.
#[derive(Default)]
struct Plan {
    current: Option<GameProfile>,
    want: Option<GameProfile>,
    due: Option<Instant>,
    retries: u32,
    /// Gave up on the last switch: try again at the next chance.
    failed: bool,
}

impl Plan {
    fn want(&mut self, g: Option<GameProfile>, now: Instant) {
        if self.want == g && (self.due.is_some() || self.current == g && !self.failed) {
            return;
        }
        self.retries = 0;
        self.due = (g != self.current || self.failed).then(|| now + if g.is_some() { ENTER_DELAY } else { LEAVE_DELAY });
        self.want = g;
        self.failed = false;
    }
    fn now(&mut self, g: Option<GameProfile>, now: Instant) {
        self.want(g, now);
        if self.due.is_some() {
            self.due = Some(now);
        }
    }
    /// The switch to make now, if one is due.
    fn take(&mut self, now: Instant) -> Option<Option<GameProfile>> {
        if self.due? > now {
            return None;
        }
        self.due = None;
        self.current = self.want.clone();
        Some(self.want.clone())
    }
    fn done(&mut self, ok: bool, now: Instant) {
        if ok {
            self.retries = 0;
        } else if self.due.is_none() && self.retries < MAX_RETRIES {
            // Asleep or unplugged: try the same switch again.
            self.retries += 1;
            self.due = Some(now + RETRY_DELAY);
        } else if self.due.is_none() {
            self.failed = true;
        }
    }
}

fn run(shared: Arc<Shared>, demo: bool) {
    use windows_sys::Win32::Storage::FileSystem::{FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW, FindNextChangeNotification};
    use windows_sys::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    unsafe {
        PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        TID.store(GetCurrentThreadId(), Ordering::Relaxed);
    }
    let dir = crate::config::path().parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let _ = std::fs::create_dir_all(&dir);
    let wdir: Vec<u16> = dir.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let change = unsafe { FindFirstChangeNotificationW(wdir.as_ptr(), 0, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE) };
    let handles = if change == INVALID_HANDLE_VALUE { vec![] } else { vec![change] };

    let mut cfg = Config::default();
    let (mut key_hook, mut desktop_hook, mut fg_hook) = (None, None, None);
    let mut reload = Some(Instant::now());
    let mut plan = Plan::default();
    if !demo && games::Switcher::new(false).pending() {
        // The last run ended during a game. Restore unless that game is still in front.
        plan.due = Some(Instant::now() + ENTER_DELAY);
    }
    loop {
        let now = Instant::now();
        if reload.is_some_and(|t| t <= now) {
            reload = None;
            if let Some(new) = read_config() {
                if new.macros != cfg.macros || new.mouse_macros != cfg.mouse_macros {
                    let any = macros::load(&new);
                    // Demo runs next to the real app: don't play its macros twice.
                    let listen = any && (!demo || std::env::var_os("RAZERLITE_TEST_INJECTED").is_some());
                    if !listen {
                        key_hook = None;
                    } else if key_hook.is_none() {
                        key_hook = macros::Hook::macros();
                    }
                    desktop_hook = any.then(|| desktop_hook.unwrap_or_else(|| EventHook::new(EVENT_SYSTEM_DESKTOPSWITCH)));
                    crate::tray::dlog(format!("macros: loaded, hook {}", if key_hook.is_some() { "on" } else { "off" }));
                }
                if new.games != cfg.games {
                    let any = new.games.iter().any(|g| g.on);
                    fg_hook = any.then(|| fg_hook.unwrap_or_else(|| EventHook::new(EVENT_SYSTEM_FOREGROUND)));
                    plan.want(foreground_game(&new), now);
                }
                cfg = new;
            }
        }
        if let Some(g) = plan.take(now) {
            crate::tray::dlog(match &g {
                Some(g) => format!("game: {} -> stage {:?}, {:?} Hz", g.exe, g.stage, g.polling),
                None => "game: restore".into(),
            });
            shared.send(Job::MouseGame(g));
        }

        let next = [reload, plan.due].into_iter().flatten().min();
        // +1: round up, so the wait doesn't end just before the deadline.
        let ms = next.map(|t| t.saturating_duration_since(Instant::now()).as_millis() as u32 + 1).unwrap_or(INFINITE);
        let r = unsafe { MsgWaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, ms, QS_ALLINPUT) };
        if !handles.is_empty() && r == WAIT_OBJECT_0 {
            unsafe { FindNextChangeNotification(change) };
            // Let the writer finish (a save can raise several notifications).
            reload = Some(Instant::now() + Duration::from_millis(100));
        }
        while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            let now = Instant::now();
            match msg.message {
                WM_FOREGROUND => plan.want(foreground_game(&cfg), now),
                WM_WINDOW_OPENING => plan.now(None, now),
                WM_GAME_DONE => plan.done(msg.wParam == 1, now),
                _ => unsafe {
                    DispatchMessageW(&msg);
                },
            }
        }
    }
}

fn foreground_game(cfg: &Config) -> Option<GameProfile> {
    if !cfg.games.iter().any(|g| g.on) {
        return None;
    }
    games::find(&cfg.games, &games::foreground_exe()?).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(n: &str) -> Option<GameProfile> {
        Some(GameProfile { exe: n.into(), on: true, stage: Some(1), polling: None })
    }

    #[test]
    fn quick_alt_tabs_change_nothing() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut p = Plan::default();
        p.want(None, t);
        assert_eq!(p.due, None, "desktop to desktop");
        p.want(g("a"), t);
        assert_eq!(p.take(at(100)), None);
        p.want(g("a"), at(200)); // another event for the same window doesn't push it back
        assert_eq!(p.take(at(300)), Some(g("a")));
        p.want(None, at(1000));
        p.want(g("a"), at(2500));
        assert_eq!((p.due, p.take(at(9000))), (None, None), "back in time");
        p.want(None, at(10_000));
        assert_eq!(p.take(at(11_900)), None);
        assert_eq!(p.take(at(12_000)), Some(None));
        assert_eq!(p.take(at(20_000)), None);
    }

    #[test]
    fn opening_our_window_restores_at_once() {
        let t = Instant::now();
        let mut p = Plan { current: g("a"), want: g("a"), ..Default::default() };
        p.now(None, t);
        assert_eq!(p.take(t), Some(None));
        p.now(None, t);
        assert_eq!(p.take(t), None);
    }

    #[test]
    fn failures_retry_then_give_up() {
        let mut t = Instant::now();
        let mut p = Plan::default();
        p.want(g("a"), t);
        let mut tries = 0;
        for _ in 0..100 {
            t += RETRY_DELAY;
            if p.take(t).is_some() {
                tries += 1;
                p.done(false, t);
            }
        }
        assert_eq!(tries, MAX_RETRIES + 1);
        // The next window change tries once more, even to the same target.
        p.want(g("a"), t);
        assert!(p.take(t + ENTER_DELAY).is_some());
        p.done(true, t);
        p.want(None, t);
        assert!(p.take(t + LEAVE_DELAY).is_some());
    }
}
