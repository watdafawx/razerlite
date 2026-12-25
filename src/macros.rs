//! Macro playback for mouse buttons.
//!
//! The Viper V3 Pro has no macro memory, so a button bound to a macro stores one of the keys
//! F13..F24 on the mouse. In the tray process a low-level keyboard hook swallows that key and
//! plays the macro with `SendInput`. Without the tray app the button just sends that F-key.
//!
//! The carrier-key scheme and parts of the key table are adapted from freenapse
//! (`src/player.rs`), MIT License, Copyright (c) 2026 MatthewSaintbull (see THIRD_PARTY_NOTICES.md).

use crate::config::{Config, Macro, MacroStep};
use crate::mouse_buttons::{BtnFn, Table};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const SLOTS: usize = 12;
const VK_F13_: u32 = 0x7c;
const VK_F24_: u32 = 0x87;
/// `dwExtraInfo` of everything we inject.
pub const INJECT_MARK: usize = 0x525a_4c4d; // "RZLM"

// ---------------------------------------------------------------- bindings

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    Times(u8),
    /// Repeat until the button is released
    Held,
    /// Repeat until the button is pressed again
    Toggle,
}

/// What a carrier key plays. Slot 0 = F13.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacroBind {
    pub slot: u8,
    pub macro_id: u32,
    pub play: Play,
}

/// The slot for playing macro `idx` this way: reuses one, or takes one that no mouse button uses.
/// Gives the macro an id on first use. None = all 12 are taken.
pub fn bind(cfg: &mut Config, idx: usize, play: Play, buttons: &Table) -> Option<u8> {
    if cfg.macros.get(idx)?.id == 0 {
        cfg.macros[idx].id = cfg.macros.iter().map(|m| m.id).chain(cfg.mouse_macros.iter().map(|b| b.macro_id)).max().unwrap_or(0) + 1;
    }
    let macro_id = cfg.macros[idx].id;
    if let Some(b) = cfg.mouse_macros.iter().find(|b| b.macro_id == macro_id && b.play == play) {
        return Some(b.slot);
    }
    let used = |s: u8| buttons.values().any(|f| f.macro_slot() == Some(s));
    let slot = (0..SLOTS as u8).find(|&s| !used(s))?;
    cfg.mouse_macros.retain(|b| b.slot != slot);
    cfg.mouse_macros.push(MacroBind { slot, macro_id, play });
    Some(slot)
}

/// Forgets bindings no button uses, so their F-keys go back to normal. True if any went.
pub fn drop_unused(cfg: &mut Config, buttons: &Table) -> bool {
    let n = cfg.mouse_macros.len();
    cfg.mouse_macros.retain(|b| buttons.values().any(|f| f.macro_slot() == Some(b.slot)));
    cfg.mouse_macros.len() != n
}

/// The binding behind a button function, if it is a macro carrier, and the macro if it still exists.
pub fn lookup(cfg: &Config, f: BtnFn) -> Option<(MacroBind, Option<&Macro>)> {
    let slot = f.macro_slot()?;
    let b = cfg.mouse_macros.iter().find(|b| b.slot == slot)?;
    Some((*b, cfg.macros.iter().find(|m| m.id == b.macro_id)))
}

// ---------------------------------------------------------------- keys

/// (stored name, shown name, virtual key, extended). Stored names match egui's `Key::name`,
/// which older recordings used.
#[rustfmt::skip] // compact lookup table: keep rows as written
const KEYS: &[(&str, &str, u16, bool)] = &[
    ("ControlLeft", "Left Ctrl", 0xa2, false), ("ControlRight", "Right Ctrl", 0xa3, true),
    ("ShiftLeft", "Left Shift", 0xa0, false), ("ShiftRight", "Right Shift", 0xa1, true),
    ("AltLeft", "Left Alt", 0xa4, false), ("AltRight", "Right Alt", 0xa5, true),
    ("SuperLeft", "Left Win", 0x5b, true), ("SuperRight", "Right Win", 0x5c, true),
    ("Menu", "Menu", 0x5d, true),
    ("Escape", "Esc", 0x1b, false), ("Tab", "Tab", 0x09, false), ("Backspace", "Backspace", 0x08, false),
    ("Enter", "Enter", 0x0d, false), ("NumpadEnter", "Num Enter", 0x0d, true), ("Space", "Space", 0x20, false),
    ("Insert", "Insert", 0x2d, true), ("Delete", "Delete", 0x2e, true), ("Home", "Home", 0x24, true),
    ("End", "End", 0x23, true), ("PageUp", "Page Up", 0x21, true), ("PageDown", "Page Down", 0x22, true),
    ("Up", "Up", 0x26, true), ("Down", "Down", 0x28, true), ("Left", "Left", 0x25, true), ("Right", "Right", 0x27, true),
    ("CapsLock", "Caps Lock", 0x14, false), ("NumLock", "Num Lock", 0x90, true), ("ScrollLock", "Scroll Lock", 0x91, false),
    ("PrintScreen", "Print Screen", 0x2c, true), ("Pause", "Pause", 0x13, false),
    ("Minus", "-", 0xbd, false), ("Equals", "=", 0xbb, false), ("OpenBracket", "[", 0xdb, false),
    ("CloseBracket", "]", 0xdd, false), ("Backslash", "\\", 0xdc, false), ("Semicolon", ";", 0xba, false),
    ("Quote", "'", 0xde, false), ("Backtick", "`", 0xc0, false), ("Comma", ",", 0xbc, false),
    ("Period", ".", 0xbe, false), ("Slash", "/", 0xbf, false), ("IntlBackslash", "< >", 0xe2, false),
    ("NumpadMultiply", "Num *", 0x6a, false), ("NumpadAdd", "Num +", 0x6b, false),
    ("NumpadSubtract", "Num -", 0x6d, false), ("NumpadDecimal", "Num .", 0x6e, false), ("NumpadDivide", "Num /", 0x6f, true),
    ("AudioVolumeMute", "Mute", 0xad, true), ("AudioVolumeDown", "Volume down", 0xae, true), ("AudioVolumeUp", "Volume up", 0xaf, true),
    ("MediaTrackNext", "Next track", 0xb0, true), ("MediaTrackPrevious", "Previous track", 0xb1, true),
    ("MediaStop", "Media stop", 0xb2, true), ("MediaPlayPause", "Play / pause", 0xb3, true),
    // Only in recordings made by older versions, which stored the shifted symbol.
    ("Colon", ":", 0xba, false), ("Plus", "+", 0xbb, false), ("Pipe", "|", 0xdc, false),
    ("Questionmark", "?", 0xbf, false), ("Exclamationmark", "!", 0x31, false),
    ("OpenCurlyBracket", "{", 0xdb, false), ("CloseCurlyBracket", "}", 0xdd, false),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Vk {
    pub code: u16,
    pub ext: bool,
}

pub fn vk_from_name(n: &str) -> Option<Vk> {
    if let Some(k) = KEYS.iter().find(|k| k.0 == n) {
        return Some(Vk { code: k.2, ext: k.3 });
    }
    let plain = |code| Some(Vk { code, ext: false });
    if let [c @ (b'A'..=b'Z' | b'0'..=b'9')] = n.as_bytes() {
        return plain(*c as u16);
    }
    if let Some(f) = n.strip_prefix('F').and_then(|s| s.parse::<u16>().ok()) {
        return (1..=24).contains(&f).then_some(Vk { code: 0x70 + f - 1, ext: false });
    }
    if let Some(d) = n.strip_prefix("Numpad").and_then(|s| s.parse::<u16>().ok()) {
        return (d <= 9).then_some(Vk { code: 0x60 + d, ext: false });
    }
    // "Vk123" / "Vk123e": keys without a name
    let s = n.strip_prefix("Vk")?;
    let (num, ext) = s.strip_suffix('e').map(|x| (x, true)).unwrap_or((s, false));
    num.parse().ok().filter(|c| (1..=254).contains(c)).map(|code| Vk { code, ext })
}

pub fn vk_name(v: Vk) -> String {
    if v.code == 0x0d && v.ext {
        return "NumpadEnter".into();
    }
    match v.code {
        0x41..=0x5a | 0x30..=0x39 => (v.code as u8 as char).to_string(),
        0x60..=0x69 => format!("Numpad{}", v.code - 0x60),
        0x70..=0x87 => format!("F{}", v.code - 0x70 + 1),
        c => match KEYS.iter().find(|k| k.2 == c) {
            Some(k) => k.0.to_string(),
            None => format!("Vk{c}{}", if v.ext { "e" } else { "" }),
        },
    }
}

/// How a stored key name is shown.
pub fn pretty(name: &str) -> String {
    if let Some(k) = KEYS.iter().find(|k| k.0 == name) {
        return k.1.into();
    }
    match (name.strip_prefix("Numpad"), name.strip_prefix("Vk")) {
        (Some(d), _) => format!("Num {d}"),
        (_, Some(c)) => format!("Key {c}"),
        _ => name.into(),
    }
}

// ---------------------------------------------------------------- playback

/// Wakes a sleeping player at once.
#[derive(Default)]
struct Stop {
    flag: Mutex<bool>,
    cv: Condvar,
}

impl Stop {
    fn set(&self) {
        *self.flag.lock().unwrap() = true;
        self.cv.notify_all();
    }
    /// Waits up to `d`. True = stop.
    fn wait(&self, d: Duration) -> bool {
        let g = self.flag.lock().unwrap();
        *self.cv.wait_timeout_while(g, d, |s| !*s).unwrap().0
    }
    fn is_set(&self) -> bool {
        *self.flag.lock().unwrap()
    }
}

/// Where key events go. `SendInput`, or a list in tests.
trait Out {
    /// False = Windows didn't take the event.
    fn key(&mut self, k: Vk, up: bool) -> bool;
}

struct Inject;

impl Out for Inject {
    fn key(&mut self, k: Vk, up: bool) -> bool {
        let mut flags = if up { KEYEVENTF_KEYUP } else { 0 };
        if k.ext {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        unsafe {
            // Games read the scan code.
            let scan = MapVirtualKeyW(k.code as u32, MAPVK_VK_TO_VSC) as u16;
            let ki = KEYBDINPUT { wVk: k.code, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: INJECT_MARK };
            let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
            SendInput(1, &i, std::mem::size_of::<INPUT>() as i32) == 1
        }
    }
}

/// Time between two rounds of a repeating macro, so an empty delay list can't flood the PC.
const ROUND_GAP: Duration = Duration::from_millis(10);
const FIXED_DELAY: Duration = Duration::from_millis(20);

fn has_keys(steps: &[MacroStep]) -> bool {
    steps.iter().any(|s| matches!(s, MacroStep::Down(k) | MacroStep::Up(k) if vk_from_name(k).is_some()))
}

/// Play until done or stopped. Every key the macro pressed is released on the way out,
/// also when it was stopped halfway or recorded without a release.
/// False = Windows refused a key event, and the macro stopped there.
#[must_use]
fn play(steps: &[MacroStep], delay_mode: u8, play: Play, out: &mut impl Out, stop: &Stop) -> bool {
    if !has_keys(steps) {
        return true;
    }
    let mut ok = true;
    let mut down: Vec<Vk> = Vec::new();
    let mut round = 0u32;
    'play: while !stop.is_set() {
        let mut first = true;
        for s in steps {
            match s {
                MacroStep::Delay(ms) => {
                    if delay_mode == 0 && stop.wait(Duration::from_millis(*ms as u64)) {
                        break 'play;
                    }
                }
                MacroStep::Down(n) | MacroStep::Up(n) => {
                    let Some(k) = vk_from_name(n) else { continue };
                    if delay_mode == 1 && !first && stop.wait(FIXED_DELAY) {
                        break 'play;
                    }
                    if stop.is_set() {
                        break 'play;
                    }
                    first = false;
                    let up = matches!(s, MacroStep::Up(_));
                    if !out.key(k, up) {
                        ok = false;
                        break 'play;
                    }
                    down.retain(|d| *d != k);
                    if !up {
                        down.push(k);
                    }
                }
            }
        }
        ok &= release(&mut down, out);
        if !ok {
            break;
        }
        round += 1;
        if matches!(play, Play::Times(n) if round >= n.max(1) as u32) || stop.wait(if delay_mode == 1 { FIXED_DELAY } else { ROUND_GAP }) {
            break;
        }
    }
    release(&mut down, out) && ok
}

/// Let go of the keys, trying a refused one a few more times: a stuck key is worse than a late one.
fn release(down: &mut Vec<Vk>, out: &mut impl Out) -> bool {
    let mut ok = true;
    for k in down.drain(..).rev() {
        ok &= (0..5).any(|i| {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(20));
            }
            out.key(k, true)
        });
    }
    ok
}

// ---------------------------------------------------------------- engine (tray process)

struct Loaded {
    steps: Arc<Vec<MacroStep>>,
    delay_mode: u8,
    play: Play,
}

#[derive(Default)]
struct Engine {
    slots: [Option<Loaded>; SLOTS],
    /// Carrier key is down (its release must be swallowed too)
    held: [bool; SLOTS],
    running: [Option<Arc<Stop>>; SLOTS],
}

static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
/// Signalled when a player thread ends.
static ENDED: Condvar = Condvar::new();

fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> R {
    f(ENGINE.lock().unwrap().get_or_insert_with(Engine::default))
}

/// Load bindings. Stops anything that is playing. True if there is something to listen for.
pub fn load(cfg: &Config) -> bool {
    let mut slots: [Option<Loaded>; SLOTS] = Default::default();
    for b in &cfg.mouse_macros {
        if let (Some(s), Some(m)) = (slots.get_mut(b.slot as usize), cfg.macros.iter().find(|m| m.id == b.macro_id && m.id != 0)) {
            *s = Some(Loaded { steps: Arc::new(m.steps.clone()), delay_mode: m.delay_mode, play: b.play });
        }
    }
    let any = slots.iter().any(Option::is_some);
    stop_all();
    with(|e| e.slots = slots);
    any
}

/// A carrier key went down or up. True = it belongs to a macro, swallow it.
pub fn trigger(slot: usize, down: bool) -> bool {
    let start = with(|e| {
        if slot >= SLOTS {
            return Err(false);
        }
        if !down {
            let was = std::mem::take(&mut e.held[slot]);
            let held_mode = matches!(e.slots[slot], Some(Loaded { play: Play::Held, .. }));
            if let (true, Some(r)) = (held_mode, &e.running[slot]) {
                r.set();
            }
            return Err(was);
        }
        let Some(l) = &e.slots[slot] else { return Err(false) };
        if std::mem::replace(&mut e.held[slot], true) {
            return Err(true); // Windows repeats a held key
        }
        if let Some(r) = &e.running[slot] {
            // Still playing: a toggle ends, the others ignore the extra press.
            if l.play == Play::Toggle {
                r.set();
            }
            return Err(true);
        }
        let stop = Arc::new(Stop::default());
        e.running[slot] = Some(stop.clone());
        Ok((l.steps.clone(), l.delay_mode, l.play, stop))
    });
    let (steps, delay_mode, mode, stop) = match start {
        Ok(x) => x,
        Err(swallow) => return swallow,
    };
    let spawned = std::thread::Builder::new().name("macro".into()).spawn(move || {
        if !play(&steps, delay_mode, mode, &mut Inject, &stop) {
            crate::tray::dlog("macro: Windows refused a key event");
            crate::state::toast("RazerLite macro stopped", "Windows blocked one of its key presses.");
        }
        with(|e| e.running[slot] = None);
        ENDED.notify_all();
    });
    if spawned.is_err() {
        with(|e| e.running[slot] = None);
    }
    true
}

pub fn stop_all() {
    with(|e| e.running.iter().flatten().for_each(|r| r.set()));
}

/// Stop and wait until every pressed key is released (before the process exits).
pub fn stop_and_wait() {
    stop_all();
    let g = ENGINE.lock().unwrap();
    let busy = |e: &mut Option<Engine>| e.as_ref().is_some_and(|e| e.running.iter().any(Option::is_some));
    let _ = ENDED.wait_timeout_while(g, Duration::from_millis(500), busy);
}

// ---------------------------------------------------------------- keyboard hook

/// The macro slot of a hooked key event, or None if it isn't ours to handle. Injected keys
/// (our own, AutoHotkey, remote desktop) never start a macro.
fn slot_for(vk: u32, flags: u32, accept_injected: bool) -> Option<usize> {
    if flags & LLKHF_INJECTED != 0 && !accept_injected {
        return None;
    }
    (VK_F13_..=VK_F24_).contains(&vk).then(|| (vk - VK_F13_) as usize)
}

/// Debug builds can test the hook without a mouse: RAZERLITE_TEST_INJECTED=1.
fn accept_injected() -> bool {
    #[cfg(debug_assertions)]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("RAZERLITE_TEST_INJECTED").is_some())
    }
    #[cfg(not(debug_assertions))]
    false
}

unsafe extern "system" fn hook_proc(code: i32, wparam: usize, lparam: isize) -> isize {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if k.dwExtraInfo != INJECT_MARK
            && let Some(slot) = slot_for(k.vkCode, k.flags, accept_injected())
            && trigger(slot, matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN))
        {
            return 1;
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// A low-level keyboard hook on its own thread: Windows waits for it on every key press,
/// so it must never sit behind other work. Dropping it removes the hook.
pub struct Hook {
    tid: u32,
}

impl Hook {
    pub fn install(name: &str, proc: HOOKPROC) -> Option<Hook> {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || unsafe {
                let h = SetWindowsHookExW(WH_KEYBOARD_LL, proc, GetModuleHandleW(std::ptr::null()), 0);
                let mut msg: MSG = std::mem::zeroed();
                // Creates the message queue before anyone posts WM_QUIT to it.
                PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                let _ = tx.send((!h.is_null()).then(|| GetCurrentThreadId()));
                if h.is_null() {
                    return;
                }
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
                UnhookWindowsHookEx(h);
            })
            .ok()?;
        rx.recv().ok().flatten().map(|tid| Hook { tid })
    }
    pub fn macros() -> Option<Hook> {
        Hook::install("macro-hook", Some(hook_proc))
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.tid, WM_QUIT, 0, 0) };
    }
}

// ---------------------------------------------------------------- recorder (window process)

struct Recording {
    steps: Vec<MacroStep>,
    down: Vec<Vk>,
    last: Option<Instant>,
    wake: Box<dyn Fn() + Send>,
}

static RECORDING: Mutex<Option<Recording>> = Mutex::new(None);

impl Recording {
    /// Returns true if the event was recorded and must not reach the window.
    fn event(&mut self, k: Vk, down: bool, focused: bool, now: Instant) -> bool {
        let held = self.down.contains(&k);
        if down && !focused || !down && !held {
            return false; // typed elsewhere, or pressed before recording started
        }
        if down && held {
            return true; // auto-repeat
        }
        if let Some(l) = self.last.replace(now) {
            let ms = now.duration_since(l).as_millis() as u32;
            if ms > 0 {
                self.steps.push(MacroStep::Delay(ms));
            }
        }
        if down {
            self.down.push(k);
            self.steps.push(MacroStep::Down(vk_name(k)));
        } else {
            self.down.retain(|d| *d != k);
            self.steps.push(MacroStep::Up(vk_name(k)));
        }
        true
    }
    fn finish(mut self) -> Vec<MacroStep> {
        for k in self.down.drain(..).rev() {
            self.steps.push(MacroStep::Up(vk_name(k)));
        }
        self.steps
    }
}

fn own_window_focused() -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    pid == std::process::id()
}

unsafe extern "system" fn record_proc(code: i32, wparam: usize, lparam: isize) -> isize {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let carrier = (VK_F13_..=VK_F24_).contains(&k.vkCode);
        // Alt+Gr sends a fake left Ctrl with scan code 0x21D; skip it.
        let fake = k.scanCode & 0x200 != 0;
        if k.dwExtraInfo != INJECT_MARK && !carrier && !fake && k.vkCode < 255 {
            let down = matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            // Num Enter shares its code with Enter; every other key takes the flag from the table.
            let named = vk_name(Vk { code: k.vkCode as u16, ext: k.flags & LLKHF_EXTENDED != 0 });
            if let Some(v) = vk_from_name(&named) {
                let mut g = RECORDING.lock().unwrap();
                if let Some(r) = g.as_mut()
                    && r.event(v, down, own_window_focused(), Instant::now())
                {
                    (r.wake)();
                    return 1;
                }
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Records keys (modifiers and Win included) while our window is focused. Recorded keys don't
/// reach the window, so Space or Tab can't press its buttons.
pub struct Recorder {
    _hook: Hook,
}

impl Recorder {
    pub fn start(wake: impl Fn() + Send + 'static) -> Option<Recorder> {
        *RECORDING.lock().unwrap() = Some(Recording { steps: Vec::new(), down: Vec::new(), last: None, wake: Box::new(wake) });
        let hook = Hook::install("macro-rec", Some(record_proc));
        if hook.is_none() {
            *RECORDING.lock().unwrap() = None;
        }
        hook.map(|_hook| Recorder { _hook })
    }
    /// Steps so far.
    pub fn steps(&self) -> Vec<MacroStep> {
        RECORDING.lock().unwrap().as_ref().map(|r| r.steps.clone()).unwrap_or_default()
    }
    /// Ends the recording. Keys still held get their release.
    pub fn finish(self) -> Vec<MacroStep> {
        RECORDING.lock().unwrap().take().map(Recording::finish).unwrap_or_default()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        RECORDING.lock().unwrap().take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mouse_buttons::default_table;

    #[derive(Default)]
    struct Log(Vec<(String, bool)>);
    impl Out for Log {
        fn key(&mut self, k: Vk, up: bool) -> bool {
            self.0.push((vk_name(k), up));
            true
        }
    }
    fn down(n: &str) -> MacroStep {
        MacroStep::Down(n.into())
    }
    fn up(n: &str) -> MacroStep {
        MacroStep::Up(n.into())
    }
    fn run(steps: &[MacroStep], mode: u8, p: Play, stop: &Stop) -> Vec<(String, bool)> {
        let mut o = Log::default();
        assert!(play(steps, mode, p, &mut o, stop));
        o.0
    }

    /// Takes `ok` events, then refuses the next `refuse`.
    struct Blocked {
        log: Log,
        ok: usize,
        refuse: usize,
    }
    impl Out for Blocked {
        fn key(&mut self, k: Vk, up: bool) -> bool {
            if self.ok > 0 {
                self.ok -= 1;
            } else if self.refuse > 0 {
                self.refuse -= 1;
                return false;
            }
            self.log.key(k, up)
        }
    }

    #[test]
    fn a_refused_press_stops_the_macro_and_releases_what_is_held() {
        // A is down, B is refused; the first try to release A is refused too.
        let mut o = Blocked { log: Log::default(), ok: 1, refuse: 2 };
        assert!(!play(&[down("A"), down("B"), up("B"), up("A")], 1, Play::Times(3), &mut o, &Stop::default()));
        assert_eq!(o.log.0, [("A".to_string(), false), ("A".to_string(), true)]);
    }

    #[test]
    fn key_names_round_trip() {
        for code in 1..=254u16 {
            for ext in [false, true] {
                let n = vk_name(Vk { code, ext });
                let v = vk_from_name(&n).unwrap_or_else(|| panic!("{n}"));
                assert_eq!(v.code, code, "{n}");
                assert_eq!(vk_name(v), n);
            }
        }
        // Names stored by older versions (egui's own) still play.
        for k in egui::Key::ALL {
            let n = k.name();
            if n.len() == 1 || n.starts_with('F') && n[1..].parse::<u8>().is_ok_and(|x| x <= 24) || ["Up", "Enter", "ControlLeft", "SuperLeft", "PageUp", "Minus", "Plus", "CapsLock"].contains(&n) {
                assert!(vk_from_name(n).is_some(), "{n}");
            }
        }
        assert_eq!(vk_from_name("NumpadEnter"), Some(Vk { code: 0x0d, ext: true }));
        assert_eq!(vk_from_name("nope"), None);
        assert_eq!((pretty("ControlLeft"), pretty("Numpad5"), pretty("A")), ("Left Ctrl".into(), "Num 5".into(), "A".into()));
    }

    #[test]
    fn plays_n_times_and_releases_what_is_left() {
        let s = [down("ControlLeft"), down("C"), up("C")]; // no release for Ctrl
        let got = run(&s, 2, Play::Times(2), &Stop::default());
        let one = [("ControlLeft", false), ("C", false), ("C", true), ("ControlLeft", true)];
        let want: Vec<_> = one.iter().chain(&one).map(|(n, u)| (n.to_string(), *u)).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn stopping_mid_delay_releases_keys_at_once() {
        let stop = Arc::new(Stop::default());
        let s2 = stop.clone();
        let t = Instant::now();
        let h = std::thread::spawn(move || run(&[down("ShiftLeft"), down("W"), MacroStep::Delay(60_000), up("W")], 0, Play::Held, &s2));
        // Not a wait for readiness: stopping before the first key is also a valid, clean end.
        std::thread::sleep(Duration::from_millis(30));
        stop.set();
        let got = h.join().unwrap();
        assert!(t.elapsed() < Duration::from_secs(5));
        let mut held = std::collections::HashSet::new();
        for (n, up) in got {
            if up {
                held.remove(&n)
            } else {
                held.insert(n)
            };
        }
        assert!(held.is_empty(), "stuck: {held:?}");
    }

    #[test]
    fn delay_modes() {
        let s = [down("A"), MacroStep::Delay(400), up("A")];
        let time = |mode| {
            let t = Instant::now();
            run(&s, mode, Play::Times(1), &Stop::default());
            t.elapsed()
        };
        assert!(time(0) >= Duration::from_millis(390));
        assert!((Duration::from_millis(19)..Duration::from_millis(390)).contains(&time(1)));
        assert!(time(2) < Duration::from_millis(200));
    }

    #[test]
    fn a_macro_without_keys_does_nothing() {
        assert!(run(&[MacroStep::Delay(1)], 0, Play::Toggle, &Stop::default()).is_empty());
        assert!(run(&[], 0, Play::Held, &Stop::default()).is_empty());
    }

    #[test]
    fn injected_keys_do_not_trigger() {
        assert_eq!(slot_for(VK_F13_, 0, false), Some(0));
        assert_eq!(slot_for(VK_F24_, LLKHF_EXTENDED, false), Some(11));
        assert_eq!(slot_for(VK_F13_, LLKHF_INJECTED, false), None);
        assert_eq!(slot_for(0x41, 0, false), None);
    }

    #[test]
    fn unbound_carriers_pass_through() {
        assert!(!trigger(7, true));
        assert!(!trigger(7, false));
        assert!(!trigger(99, true));
    }

    #[test]
    fn binding_reuses_and_recycles_slots() {
        let mut cfg = Config::default();
        for i in 0..14 {
            cfg.macros.push(Macro { id: 0, name: format!("m{i}"), steps: vec![], delay_mode: 0 });
        }
        let mut t = default_table();
        assert_eq!(bind(&mut cfg, 0, Play::Times(1), &t), Some(0));
        t.insert((4, 0), BtnFn::macro_carrier(0));
        assert_eq!(bind(&mut cfg, 0, Play::Times(1), &t), Some(0), "same macro, same way");
        assert_eq!(bind(&mut cfg, 0, Play::Held, &t), Some(1), "played differently");
        // Slot 1 was never put on a button, so it is free again.
        assert_eq!(bind(&mut cfg, 1, Play::Held, &t), Some(1));
        assert_eq!(cfg.mouse_macros.len(), 2);
        assert_ne!(cfg.macros[0].id, cfg.macros[1].id);
        let (b, m) = lookup(&cfg, BtnFn::macro_carrier(1)).unwrap();
        assert_eq!((b.play, m.unwrap().name.as_str()), (Play::Held, "m1"));
        cfg.macros.remove(1);
        assert!(lookup(&cfg, BtnFn::macro_carrier(1)).unwrap().1.is_none(), "deleted macro");
        // A deleted macro's id is not reused while a button still points at it.
        assert_eq!(bind(&mut cfg, 1, Play::Held, &t), Some(1));
        assert_eq!(cfg.macros[1].id, 3);
        assert!(drop_unused(&mut cfg, &t), "slot 1 is on no button");
        assert_eq!(cfg.mouse_macros.iter().map(|b| b.slot).collect::<Vec<_>>(), [0]);
        assert!(!drop_unused(&mut cfg, &t));
        for s in 0..12 {
            t.insert((s + 100, 0), BtnFn::macro_carrier(s));
        }
        assert_eq!(bind(&mut cfg, 5, Play::Toggle, &t), None, "all 12 in use");
    }

    #[test]
    fn records_modifiers_with_delays() {
        let mut r = Recording { steps: vec![], down: vec![], last: None, wake: Box::new(|| ()) };
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let (ctrl, win, c) = (vk_from_name("ControlLeft").unwrap(), vk_from_name("SuperLeft").unwrap(), vk_from_name("C").unwrap());
        assert!(!r.event(c, false, true, at(0)), "release of a key pressed before recording");
        assert!(!r.event(c, true, false, at(1)), "typed in another window");
        assert!(r.event(ctrl, true, true, at(10)));
        assert!(r.event(c, true, true, at(60)));
        assert!(r.event(c, true, true, at(560)), "auto-repeat is swallowed");
        assert!(r.event(c, false, false, at(90)), "release counts even if focus was lost");
        assert!(r.event(win, true, true, at(100)));
        let want = vec![down("ControlLeft"), MacroStep::Delay(50), down("C"), MacroStep::Delay(30), up("C"), MacroStep::Delay(10), down("SuperLeft"), up("SuperLeft"), up("ControlLeft")];
        assert_eq!(r.finish(), want);
    }
}
