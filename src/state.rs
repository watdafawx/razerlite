//! Shared device state + the background I/O thread.
//! The thread outlives any window: the tray keeps it running so battery and low-battery
//! alerts work while no UI is open. Windows read `Snapshot` and send `Job`s.

use crate::device::{self as d, DpiStages, Effect, KeyAssign, KeyFn};
use crate::games::{GameProfile, Switcher};
use crate::keymap;
use crate::mouse_buttons::{self as mb, BtnFn};
use anyhow::{Result, anyhow};
use hidapi::{HidApi, HidDevice};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BATTERY_POLL: Duration = Duration::from_secs(300);
/// Longest a closing window process waits for its queued device writes.
pub const EXIT_TIMEOUT: Duration = Duration::from_secs(20);

/// What a process needs from the device thread.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// Tray process: no per-key reads, owns the battery toasts.
    Tray,
    /// Popover process: no per-key reads.
    Popover,
    /// Full window: also reads every key's assignment.
    Full,
}

pub enum Job {
    Refresh,
    Battery,
    KbThresholds {
        keys: Vec<u8>,
        press: u8,
        release: u8,
    },
    KbFunction {
        keys: Vec<u8>,
        mode: u8,
        f: Option<KeyFn>,
    },
    KbDebounce([u8; 4]),
    KbPolling(u8),
    KbBrightness(u8),
    KbEffect(Effect, [u8; 3], u8),
    MouseStages(DpiStages),
    /// Hz
    MousePolling(u16),
    MouseSleep(u16),
    MouseLowBatt(u8),
    /// Answered once every job queued before it is done. See `Shared::finish`.
    Flush(Sender<()>),
    /// Reopen and reread devices that came, went or stopped answering. Silent.
    Reconnect {
        kb: bool,
        mouse: bool,
    },
    MouseButton {
        button: u8,
        layer: u8,
        f: BtnFn,
    },
    MouseButtonsReset,
    /// Settings for the game in the foreground, None = back to the desktop ones
    MouseGame(Option<GameProfile>),
}

#[derive(Clone, Default)]
pub struct KbState {
    pub fw: String,
    pub profile: u8,
    pub debounce: [u8; 4],
    pub polling: u8,
    pub brightness: u8,
    pub effect: Effect,
    pub color: [u8; 3],
    /// key id -> (press, release) bytes, normal layer
    pub thresholds: HashMap<u8, (u8, u8)>,
    /// (key id, layer) -> function
    pub functions: HashMap<(u8, u8), KeyFn>,
    pub keys_loaded: bool,
    /// Settings (`UNREAD_*`) that have never been read: what's in the field is a placeholder.
    pub unread: u8,
}

pub const UNREAD_BRIGHTNESS: u8 = 1;
pub const UNREAD_EFFECT: u8 = 2;
pub const UNREAD_DEBOUNCE: u8 = 4;
pub const UNREAD_POLLING: u8 = 8;
pub const UNREAD_SLEEP: u8 = 16;
pub const UNREAD_LOW_BATT: u8 = 32;

/// A setting that was just read, else the last one read, else a placeholder marked as such.
/// Failures are collected in `failed`, to be reported and retried.
fn keep<T>(read: Result<T>, last: Option<T>, placeholder: T, flag: u8, name: &'static str, unread: &mut u8, failed: &mut Vec<&'static str>) -> T {
    read.unwrap_or_else(|_| {
        failed.push(name);
        last.unwrap_or_else(|| {
            *unread |= flag;
            placeholder
        })
    })
}

fn read_error(device: &str, failed: &[&str]) -> Result<()> {
    if failed.is_empty() { Ok(()) } else { Err(anyhow!("couldn't read {} from the {device}, trying again", failed.join(", "))) }
}

#[derive(Clone, Default)]
pub struct MouseState {
    pub fw: String,
    pub stages: DpiStages,
    pub dpi: (u16, u16),
    /// Hz, 0 if never read
    pub polling: u16,
    /// Over the cable, which limits the polling rate
    pub wired: bool,
    pub unread: u8,
    pub battery: u8,
    pub charging: bool,
    pub sleep: u16,
    pub low_batt: u8,
    /// (button, layer) -> function. None = not read (tray process, or the read failed).
    pub buttons: Option<mb::Table>,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub kb: Option<KbState>,
    pub mouse: Option<MouseState>,
    pub busy: bool,
    pub progress: f32,
    pub status: String,
    pub error: Option<String>,
    pub synapse_running: bool,
    pub demo: bool,
}

/// The device values the popover shows. The tray passes them to a new popover (as `--seed`) so it
/// draws filled in on its first frame; its own reads then replace them.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Seed {
    kb: Option<(Effect, [u8; 3], u8, u8)>,
    mouse: Option<SeedMouse>,
    synapse: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SeedMouse {
    stages: DpiStages,
    dpi: (u16, u16),
    polling: u16,
    wired: bool,
    unread: u8,
    battery: u8,
    charging: bool,
    low_batt: u8,
}

impl Seed {
    /// Hex, so it survives a command line without quoting.
    pub fn encode(s: &Snapshot) -> String {
        let seed = Seed {
            kb: s.kb.as_ref().map(|k| (k.effect, k.color, k.brightness, k.unread)),
            mouse: s.mouse.as_ref().map(|m| SeedMouse {
                stages: m.stages.clone(),
                dpi: m.dpi,
                polling: m.polling,
                wired: m.wired,
                unread: m.unread,
                battery: m.battery,
                charging: m.charging,
                low_batt: m.low_batt,
            }),
            synapse: s.synapse_running,
        };
        serde_json::to_vec(&seed).unwrap_or_default().iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn decode(hex: &str) -> Option<Seed> {
        let bytes: Option<Vec<u8>> = (0..hex.len()).step_by(2).map(|i| hex.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok())).collect();
        serde_json::from_slice(&bytes?).ok()
    }

    fn apply(self, s: &mut Snapshot) {
        s.kb = self.kb.map(|(effect, color, brightness, unread)| KbState { effect, color, brightness, unread, ..Default::default() });
        s.mouse = self.mouse.map(|m| MouseState {
            stages: m.stages,
            dpi: m.dpi,
            polling: m.polling,
            wired: m.wired,
            unread: m.unread,
            battery: m.battery,
            charging: m.charging,
            low_batt: m.low_batt,
            ..Default::default()
        });
        s.synapse_running = self.synapse;
    }
}

type Waker = Arc<dyn Fn() + Send + Sync>;

pub struct Shared {
    pub snap: Mutex<Snapshot>,
    jobs: Mutex<Sender<Job>>,
    wakers: Mutex<Vec<(u64, Waker)>>,
    /// The process is exiting: skip reads nobody will look at.
    closing: AtomicBool,
}

impl Shared {
    pub fn send(&self, j: Job) {
        {
            let mut s = self.snap.lock().unwrap();
            s.busy = true;
            s.progress = 0.0;
            s.error = None;
        }
        let _ = self.jobs.lock().unwrap().send(j);
    }
    /// Unlike `send`, leaves the busy state and any shown error alone.
    pub fn reconnect(&self, kb: bool, mouse: bool) {
        let _ = self.jobs.lock().unwrap().send(Job::Reconnect { kb, mouse });
    }
    /// Call before the process exits: waits (at most `timeout`) for the queued and running jobs,
    /// so no write is dropped or cut off. Returns false if it gave up.
    pub fn finish(&self, timeout: Duration) -> bool {
        self.closing.store(true, Ordering::Relaxed);
        let (tx, rx) = std::sync::mpsc::channel();
        // A send error means the device thread is gone, so there's nothing left to wait for.
        if self.jobs.lock().unwrap().send(Job::Flush(tx)).is_err() {
            return true;
        }
        !matches!(rx.recv_timeout(timeout), Err(RecvTimeoutError::Timeout))
    }
    fn closing(&self) -> bool {
        self.closing.load(Ordering::Relaxed)
    }
    pub fn get(&self) -> Snapshot {
        self.snap.lock().unwrap().clone()
    }
    /// Register a callback run after every state change. Returns a handle for `remove_waker`.
    pub fn add_waker(&self, f: Waker) -> u64 {
        let mut w = self.wakers.lock().unwrap();
        let id = w.iter().map(|x| x.0).max().unwrap_or(0) + 1;
        w.push((id, f));
        id
    }
    pub fn remove_waker(&self, id: u64) {
        self.wakers.lock().unwrap().retain(|x| x.0 != id);
    }
    fn wake(&self) {
        let w: Vec<Waker> = self.wakers.lock().unwrap().iter().map(|x| x.1.clone()).collect();
        for f in w {
            f();
        }
    }
    fn update(&self, f: impl FnOnce(&mut Snapshot)) {
        f(&mut self.snap.lock().unwrap());
        self.wake();
    }
}

pub fn spawn(demo: bool, role: Role) -> Arc<Shared> {
    spawn_seeded(demo, role, None)
}

/// `spawn`, starting from values another process already read.
pub fn spawn_seeded(demo: bool, role: Role, seed: Option<Seed>) -> Arc<Shared> {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut snap = Snapshot { demo, busy: true, status: "Reading devices…".into(), ..Default::default() };
    if let Some(seed) = seed {
        seed.apply(&mut snap);
    }
    let shared = Arc::new(Shared { snap: Mutex::new(snap), jobs: Mutex::new(tx.clone()), wakers: Mutex::new(Vec::new()), closing: AtomicBool::new(false) });
    let s2 = shared.clone();
    std::thread::Builder::new()
        .name("razer-io".into())
        .spawn(move || {
            if demo {
                demo_loop(s2, rx);
            } else {
                io_loop(s2, rx, role);
            }
        })
        .expect("spawn io thread");
    if !demo {
        crate::devwatch::spawn(shared.clone());
    }
    let _ = tx.send(Job::Refresh);
    shared
}

// ---------------------------------------------------------------- real devices

struct Io {
    api: HidApi,
    kb: Option<HidDevice>,
    mouse: Option<HidDevice>,
    /// Present and answering at the last read. Otherwise it gets retried.
    kb_ok: bool,
    mouse_ok: bool,
    profile: u8,
    assigns: HashMap<(u8, u8), KeyAssign>,
    shared: Arc<Shared>,
    low_alerted: bool,
    levels_alerted: Vec<u8>,
    full_alerted: bool,
    role: Role,
    game: Switcher,
}

fn io_loop(shared: Arc<Shared>, rx: Receiver<Job>, role: Role) {
    let api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            shared.update(|s| s.error = Some(format!("HID init failed: {e}")));
            return;
        }
    };
    let mut io = Io {
        api,
        kb: None,
        mouse: None,
        kb_ok: false,
        mouse_ok: false,
        profile: 1,
        assigns: HashMap::new(),
        shared,
        low_alerted: false,
        levels_alerted: Vec::new(),
        full_alerted: false,
        role,
        game: Switcher::new(false),
    };
    let mut next_battery = Instant::now() + BATTERY_POLL;
    let (mut retry, mut attempt) = (None::<Instant>, 0);
    loop {
        let wake = retry.map_or(next_battery, |r| r.min(next_battery));
        let job = match rx.recv_timeout(wake.saturating_duration_since(Instant::now())) {
            Ok(j) => {
                // Something happened (device event, reload): start the backoff over.
                if matches!(j, Job::Refresh | Job::Reconnect { .. }) {
                    attempt = 0;
                }
                j
            }
            Err(RecvTimeoutError::Timeout) if retry.is_some_and(|r| r <= Instant::now()) => Job::Reconnect { kb: !io.kb_ok, mouse: !io.mouse_ok },
            Err(RecvTimeoutError::Timeout) => Job::Battery,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let reading = matches!(job, Job::Refresh | Job::Battery | Job::Reconnect { .. });
        let background = matches!(job, Job::Reconnect { .. });
        if matches!(job, Job::Battery) {
            next_battery = Instant::now() + BATTERY_POLL;
        }
        let (kb_was_ok, mouse_was_ok) = (io.kb_ok, io.mouse_ok);
        let res = io.run(job);
        let recovered = (io.kb_ok && !kb_was_ok) || (io.mouse_ok && !mouse_was_ok);
        if io.kb_ok && io.mouse_ok {
            (retry, attempt) = (None, 0);
        } else if reading {
            retry = Some(Instant::now() + retry_delay(attempt));
            attempt += 1;
        }
        io.shared.update(|s| {
            match res {
                // A retry that still fails says nothing new; one that brings a device back clears the old error.
                Err(e) if !background => s.error = Some(format!("{e:#}")),
                Ok(()) if background && recovered => s.error = None,
                _ => {}
            }
            if !background {
                s.busy = false;
            }
            s.progress = 1.0;
            s.synapse_running = synapse_running();
        });
    }
}

/// Backoff for a missing or silent device (2 s doubling to 60 s): a sleeping mouse or an
/// unplugged keyboard must not be polled in a tight loop.
fn retry_delay(attempt: u32) -> Duration {
    Duration::from_secs((2u64 << attempt.min(5)).min(60))
}

impl Io {
    fn kb(&self) -> Result<&HidDevice> {
        self.kb.as_ref().ok_or_else(|| anyhow!("keyboard not connected"))
    }
    fn mouse(&self) -> Result<&HidDevice> {
        self.mouse.as_ref().ok_or_else(|| anyhow!("mouse not connected"))
    }
    fn status(&self, s: impl Into<String>) {
        let s = s.into();
        self.shared.update(|x| x.status = s);
    }
    fn progress(&self, p: f32) {
        self.shared.update(|x| x.progress = p);
    }
    fn kb_mut(&self, f: impl FnOnce(&mut KbState)) {
        self.shared.update(|x| {
            if let Some(k) = &mut x.kb {
                f(k)
            }
        });
    }
    fn mouse_mut(&self, f: impl FnOnce(&mut MouseState)) {
        self.shared.update(|x| {
            if let Some(m) = &mut x.mouse {
                f(m)
            }
        });
    }

    fn run(&mut self, job: Job) -> Result<()> {
        match job {
            Job::Refresh => self.refresh(),
            Job::Battery => self.battery(),
            Job::KbThresholds { keys, press, release } => self.thresholds(&keys, press, release),
            Job::KbFunction { keys, mode, f } => self.functions(&keys, mode, f),
            Job::KbDebounce(v) => {
                d::kb_set_debounce(self.kb()?, v)?;
                self.kb_mut(|k| {
                    k.debounce = v;
                    k.unread &= !UNREAD_DEBOUNCE
                });
                self.status("Debounce saved");
                Ok(())
            }
            Job::KbPolling(c) => {
                d::kb_set_polling(self.kb()?, c)?;
                self.kb_mut(|k| {
                    k.polling = c;
                    k.unread &= !UNREAD_POLLING
                });
                self.status("Keyboard polling rate saved");
                Ok(())
            }
            Job::KbBrightness(v) => {
                d::kb_set_brightness(self.kb()?, v)?;
                self.kb_mut(|k| {
                    k.brightness = v;
                    k.unread &= !UNREAD_BRIGHTNESS
                });
                Ok(())
            }
            Job::KbEffect(e, rgb, s) => {
                d::kb_set_effect(self.kb()?, e, rgb, s)?;
                self.kb_mut(|k| {
                    k.effect = e;
                    k.color = rgb;
                    k.unread &= !UNREAD_EFFECT
                });
                self.status(format!("Lighting: {}", e.name()));
                Ok(())
            }
            Job::MouseStages(s) => {
                d::mouse_set_stages(self.mouse()?, &s)?;
                self.status("DPI saved");
                self.refresh_mouse()
            }
            Job::MousePolling(hz) => {
                d::mouse_set_polling(self.mouse()?, hz)?;
                self.mouse_mut(|m| {
                    m.polling = hz;
                    m.unread &= !UNREAD_POLLING
                });
                self.status("Mouse polling rate saved");
                Ok(())
            }
            Job::MouseSleep(s) => {
                d::mouse_set_sleep(self.mouse()?, s)?;
                self.mouse_mut(|m| {
                    m.sleep = s;
                    m.unread &= !UNREAD_SLEEP
                });
                self.status("Sleep timer saved");
                Ok(())
            }
            Job::MouseLowBatt(p) => {
                d::mouse_set_low_batt(self.mouse()?, p)?;
                self.mouse_mut(|m| {
                    m.low_batt = p;
                    m.unread &= !UNREAD_LOW_BATT
                });
                self.status("Low-battery level saved");
                Ok(())
            }
            Job::Flush(done) => {
                let _ = done.send(());
                Ok(())
            }
            Job::Reconnect { kb, mouse } => self.reconnect(kb, mouse),
            Job::MouseButton { button, layer, f } => {
                let r = mb::set(self.mouse()?, button, layer, f);
                self.reread_buttons();
                r?;
                self.status("Button saved");
                Ok(())
            }
            Job::MouseButtonsReset => {
                let r = mb::reset(self.mouse()?);
                self.reread_buttons();
                r?;
                self.status("Default buttons restored");
                Ok(())
            }
            Job::MouseGame(g) => {
                let r = match &self.mouse {
                    Some(m) => self.game.apply(m, g.as_ref()),
                    None => Err(anyhow!("mouse not connected")),
                };
                crate::background::game_done(r.is_ok());
                r?;
                self.refresh_mouse()
            }
        }
    }

    fn refresh(&mut self) -> Result<()> {
        self.status("Reading devices…");
        let r = self.reconnect(true, true);
        self.status("Ready");
        r
    }

    /// (Re)open the given devices and read their settings.
    fn reconnect(&mut self, kb: bool, mouse: bool) -> Result<()> {
        let _ = self.api.refresh_devices();
        let mres = if mouse { self.connect_mouse() } else { Ok(()) };
        let kres = if kb { self.connect_kb() } else { Ok(()) };
        mres.and(kres)
    }

    /// Use the first mouse interface that answers: with the cable in, the dongle may still be there.
    /// If none does (mouse asleep), keep one open and the last known state, and retry later.
    fn connect_mouse(&mut self) -> Result<()> {
        self.mouse_ok = false;
        let mut silent = None;
        for pid in d::MOUSE_PIDS {
            let Ok(dev) = d::open(&self.api, pid, d::MOUSE_IFACE) else { continue };
            self.mouse = Some(dev);
            match self.refresh_mouse() {
                Ok(()) => {
                    self.mouse_ok = true;
                    return Ok(());
                }
                Err(e) => silent = silent.or(Some((self.mouse.take(), e))),
            }
        }
        match silent {
            Some((dev, e)) => {
                self.mouse = dev;
                Err(e)
            }
            None => {
                self.mouse = None;
                self.refresh_mouse()
            }
        }
    }

    fn connect_kb(&mut self) -> Result<()> {
        self.kb = d::open(&self.api, d::KB_PID, d::KB_IFACE).ok();
        let res = self.refresh_kb();
        self.kb_ok = self.kb.is_some() && res.is_ok();
        res
    }

    fn battery(&mut self) -> Result<()> {
        let Some(m) = &self.mouse else { return Ok(()) };
        let (b, c) = d::mouse_battery(m).inspect_err(|_| self.mouse_ok = false)?;
        self.mouse_mut(|x| {
            x.battery = b;
            x.charging = c
        });
        let cfg = crate::config::Config::load();
        let warn = self.shared.get().mouse.map(|m| m.low_batt).unwrap_or(15).max(5);
        if b <= warn && !c && !self.low_alerted {
            self.low_alerted = true;
            if self.role == Role::Tray && cfg.low_battery_toast {
                toast("Viper V3 Pro battery low", &format!("{b}% left. Plug it in soon."));
            }
        } else if b > warn + 5 || c {
            self.low_alerted = false;
        }
        let (fire, keep) = level_alerts(b, c, &cfg.battery_levels, &self.levels_alerted);
        self.levels_alerted = keep;
        if let (Some(l), true) = (fire, self.role == Role::Tray) {
            toast("Viper V3 Pro battery", &format!("Down to {b}% (your {l}% alert)."));
        }
        let full = c && b >= 100;
        if full && !self.full_alerted && self.role == Role::Tray && cfg.full_charge_toast {
            toast("Viper V3 Pro charged", "Battery is full. You can unplug it.");
        }
        self.full_alerted = full || (c && self.full_alerted);
        Ok(())
    }

    fn reread_buttons(&self) {
        let t = self.mouse.as_ref().and_then(|m| mb::read_all(m).ok());
        self.mouse_mut(|m| m.buttons = t);
    }

    fn refresh_mouse(&mut self) -> Result<()> {
        let old = self.shared.get().mouse;
        let mut failed = Vec::new();
        let st = match &self.mouse {
            Some(m) => {
                let (battery, charging) = d::mouse_battery(m)?;
                let wired = d::mouse_is_wired(m);
                // What was read over the other connection doesn't say anything about this one.
                let last = old.filter(|o| o.wired == wired);
                let known = |flag: u8| last.as_ref().filter(|o| o.unread & flag == 0);
                let mut unread = 0;
                let polling = keep(d::mouse_get_polling(m), known(UNREAD_POLLING).map(|o| o.polling), 0, UNREAD_POLLING, "polling rate", &mut unread, &mut failed);
                let sleep = keep(d::mouse_get_sleep(m), known(UNREAD_SLEEP).map(|o| o.sleep), 0, UNREAD_SLEEP, "sleep timer", &mut unread, &mut failed);
                let low_batt = keep(d::mouse_get_low_batt(m), known(UNREAD_LOW_BATT).map(|o| o.low_batt), 0, UNREAD_LOW_BATT, "low-battery level", &mut unread, &mut failed);
                Some(MouseState {
                    fw: d::firmware(m).unwrap_or_default(),
                    stages: d::mouse_get_stages(m)?,
                    dpi: d::mouse_get_dpi(m)?,
                    polling,
                    wired,
                    unread,
                    battery,
                    charging,
                    sleep,
                    low_batt,
                    buttons: if self.role != Role::Full { None } else { mb::read_all(m).ok() },
                })
            }
            None => None,
        };
        self.shared.update(|s| s.mouse = st);
        read_error("mouse", &failed)
    }

    fn refresh_kb(&mut self) -> Result<()> {
        let Some(kb) = &self.kb else {
            self.shared.update(|s| s.kb = None);
            return Ok(());
        };
        let profs = d::kb_profiles(kb)?;
        self.profile = profs.active;
        let old = self.shared.get().kb;
        let known = |flag: u8| old.as_ref().filter(|o| o.unread & flag == 0);
        let (mut unread, mut failed) = (0, Vec::new());
        let effect = d::kb_get_effect(kb).map(|(e, c, _)| (e, c));
        let (effect, color) = keep(effect, known(UNREAD_EFFECT).map(|o| (o.effect, o.color)), (Effect::Static, [68, 214, 44]), UNREAD_EFFECT, "lighting effect", &mut unread, &mut failed);
        let debounce = keep(d::kb_get_debounce(kb), known(UNREAD_DEBOUNCE).map(|o| o.debounce), [0; 4], UNREAD_DEBOUNCE, "debounce", &mut unread, &mut failed);
        let polling = keep(d::kb_get_polling(kb), known(UNREAD_POLLING).map(|o| o.polling), 0, UNREAD_POLLING, "polling rate", &mut unread, &mut failed);
        let brightness = keep(d::kb_get_brightness(kb), known(UNREAD_BRIGHTNESS).map(|o| o.brightness), 0, UNREAD_BRIGHTNESS, "brightness", &mut unread, &mut failed);
        let st = KbState { fw: d::firmware(kb).unwrap_or_default(), profile: profs.active, debounce, polling, brightness, effect, color, unread, ..Default::default() };
        self.shared.update(|s| s.kb = Some(st));
        if self.role != Role::Full {
            return read_error("keyboard", &failed);
        }

        self.assigns.clear();
        let ids = keymap::all_ids();
        let (mut th, mut fns) = (HashMap::new(), HashMap::new());
        let mut fails = 0;
        for (i, &k) in ids.iter().enumerate() {
            // Queued writes must not wait behind reads for a window that's gone.
            if self.shared.closing() {
                return Ok(());
            }
            for mode in 0..=1u8 {
                match d::kb_get_key(kb, self.profile, k, mode) {
                    Ok(a) => {
                        fails = 0;
                        if mode == 0 {
                            th.insert(k, (a.press(), a.release()));
                        }
                        fns.insert((k, mode), a.function());
                        self.assigns.insert((k, mode), a);
                    }
                    Err(e) => {
                        fails += 1;
                        if fails >= 4 {
                            return Err(anyhow!("keyboard busy, stopped reading keys: {e:#}"));
                        }
                    }
                }
            }
            if i % 10 == 0 {
                self.progress(i as f32 / ids.len() as f32);
            }
        }
        self.kb_mut(|k| {
            k.thresholds = th;
            k.functions = fns;
            k.keys_loaded = true;
        });
        read_error("keyboard", &failed)
    }

    fn assign(&mut self, k: u8, mode: u8) -> Result<KeyAssign> {
        if let Some(a) = self.assigns.get(&(k, mode)) {
            return Ok(a.clone());
        }
        let a = d::kb_get_key(self.kb()?, self.profile, k, mode)?;
        self.assigns.insert((k, mode), a.clone());
        Ok(a)
    }

    fn thresholds(&mut self, keys: &[u8], press: u8, release: u8) -> Result<()> {
        let mut failed = 0;
        for (i, &k) in keys.iter().enumerate() {
            for mode in 0..=1u8 {
                let r = self.assign(k, mode).and_then(|cur| d::kb_set_thresholds(self.kb()?, &cur, press, release));
                match r {
                    Ok(a) => {
                        self.assigns.insert((k, mode), a);
                    }
                    Err(_) => failed += 1,
                }
            }
            self.kb_mut(|s| {
                s.thresholds.insert(k, (press, release));
            });
            self.progress(i as f32 / keys.len() as f32);
        }
        if failed > 0 {
            return Err(anyhow!("{failed} key writes failed"));
        }
        self.status(format!("Saved actuation for {} keys", keys.len()));
        Ok(())
    }

    fn functions(&mut self, keys: &[u8], mode: u8, f: Option<KeyFn>) -> Result<()> {
        for &k in keys {
            if k == keymap::FN_KEY {
                continue;
            }
            let target = match f {
                Some(f) => f,
                None => KeyFn::Key { hid: keymap::default_hid(k).ok_or_else(|| anyhow!("no default for key {k}"))?, mods: 0 },
            };
            let cur = self.assign(k, mode)?;
            let a = d::kb_set_function(self.kb()?, &cur, target)?;
            self.assigns.insert((k, mode), a);
            self.kb_mut(|s| {
                s.functions.insert((k, mode), target);
            });
        }
        self.status(format!("Saved {} key{}", keys.len(), if keys.len() == 1 { "" } else { "s" }));
        Ok(())
    }
}

// ---------------------------------------------------------------- demo devices

/// Fake devices for UI work and screenshots (`--demo`). No HID access at all.
fn demo_loop(shared: Arc<Shared>, rx: Receiver<Job>) {
    let mut kb = KbState { fw: "1.6".into(), profile: 1, debounce: [0, 0, 4, 0], polling: 1, brightness: 220, effect: Effect::Static, color: [68, 214, 44], keys_loaded: true, ..Default::default() };
    for k in keymap::all_ids() {
        let v = if keymap::WASD.contains(&k) { (d::mm_to_byte(1.5), d::mm_to_byte(1.3)) } else { (d::mm_to_byte(2.0), d::mm_to_byte(1.6)) };
        kb.thresholds.insert(k, v);
        for m in 0..=1 {
            kb.functions.insert((k, m), KeyFn::Key { hid: keymap::default_hid(k).unwrap_or(0), mods: 0 });
        }
    }
    let mut mouse = MouseState {
        fw: "1.11".into(),
        stages: DpiStages { active: 3, stages: vec![(400, 400), (800, 800), (1200, 1200), (1600, 1600)] },
        dpi: (1200, 1200),
        polling: 1000,
        wired: false,
        unread: 0,
        battery: 98,
        charging: false,
        sleep: 120,
        low_batt: 30,
        buttons: Some(mb::default_table()),
    };
    let mut game = Switcher::new(true);
    loop {
        let job = match rx.recv_timeout(BATTERY_POLL) {
            Ok(j) => j,
            Err(RecvTimeoutError::Timeout) => Job::Battery,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        std::thread::sleep(Duration::from_millis(120));
        let mut status = "Saved (demo)".to_string();
        let mut error = None;
        match job {
            Job::Refresh => status = "Ready (demo devices)".into(),
            Job::Battery => {}
            Job::KbThresholds { keys, press, release } => {
                for k in keys {
                    kb.thresholds.insert(k, (press, release));
                }
            }
            Job::KbFunction { keys, mode, f } => {
                for k in keys {
                    let f = f.unwrap_or(KeyFn::Key { hid: keymap::default_hid(k).unwrap_or(0), mods: 0 });
                    kb.functions.insert((k, mode), f);
                }
            }
            Job::KbDebounce(v) => kb.debounce = v,
            Job::KbPolling(c) => kb.polling = c,
            Job::KbBrightness(v) => kb.brightness = v,
            Job::KbEffect(e, c, _) => {
                kb.effect = e;
                kb.color = c
            }
            Job::MouseStages(s) => {
                mouse.dpi = s.stages[(s.active as usize).clamp(1, s.stages.len()) - 1];
                mouse.stages = s
            }
            Job::MousePolling(c) => mouse.polling = c,
            Job::MouseSleep(s) => mouse.sleep = s,
            Job::MouseLowBatt(p) => mouse.low_batt = p,
            Job::Flush(done) => {
                let _ = done.send(());
                continue;
            }
            Job::Reconnect { .. } => {}
            Job::MouseButton { button, layer, f } => {
                error = mouse.buttons.as_mut().and_then(|t| mb::set(t, button, layer, f).err());
            }
            Job::MouseButtonsReset => mouse.buttons = Some(mb::default_table()),
            Job::MouseGame(g) => {
                error = game.apply(&mut mouse, g.as_ref()).err();
                crate::background::game_done(error.is_none());
                crate::tray::dlog(format!("demo mouse: {} DPI, {} Hz, {:?}", mouse.dpi.0, mouse.polling, error));
            }
        }
        let (k, m) = (kb.clone(), mouse.clone());
        shared.update(|s| {
            s.kb = Some(k);
            s.mouse = Some(m);
            s.busy = false;
            s.progress = 1.0;
            s.status = status;
            if let Some(e) = error {
                s.error = Some(format!("{e:#}"));
            }
        });
    }
}

impl crate::games::LiveMouse for &mut MouseState {
    fn stages(&self) -> Result<DpiStages> {
        Ok(self.stages.clone())
    }
    fn dpi(&self) -> Result<(u16, u16)> {
        Ok(self.dpi)
    }
    fn set_dpi(&mut self, v: (u16, u16)) -> Result<()> {
        self.dpi = v;
        Ok(())
    }
    fn set_stages(&mut self, s: &DpiStages) -> Result<()> {
        self.stages = s.clone();
        Ok(())
    }
    fn polling(&self) -> Result<u16> {
        Ok(self.polling)
    }
    fn set_polling(&mut self, hz: u16) -> Result<()> {
        self.polling = hz;
        Ok(())
    }
}

// ---------------------------------------------------------------- helpers

pub fn synapse_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                let n = String::from_utf16_lossy(&e.szExeFile[..e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)]);
                if n.eq_ignore_ascii_case("RazerAppEngine.exe") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

/// Opt-in level alerts. Returns the level to announce (lowest newly crossed, one toast per poll)
/// and the levels that stay alerted. A level re-arms once charging or 5% above it.
fn level_alerts(b: u8, charging: bool, levels: &[u8], alerted: &[u8]) -> (Option<u8>, Vec<u8>) {
    if charging {
        return (None, Vec::new());
    }
    let mut keep: Vec<u8> = alerted.iter().copied().filter(|&l| levels.contains(&l) && b <= l.saturating_add(5)).collect();
    let fresh: Vec<u8> = levels.iter().copied().filter(|&l| b <= l && !keep.contains(&l)).collect();
    keep.extend(&fresh);
    (fresh.into_iter().min(), keep)
}

pub fn toast(title: &str, body: &str) {
    let _ = tauri_winrt_notification::Toast::new(tauri_winrt_notification::Toast::POWERSHELL_APP_ID).title(title).text1(body).show();
}

#[cfg(test)]
mod seed_tests {
    use super::*;

    #[test]
    fn a_popover_starts_with_the_trays_values() {
        let from = Snapshot {
            kb: Some(KbState { effect: Effect::Spectrum, color: [1, 2, 3], brightness: 90, ..Default::default() }),
            mouse: Some(MouseState { battery: 77, polling: 1000, stages: DpiStages { active: 1, stages: vec![(800, 800)] }, ..Default::default() }),
            ..Default::default()
        };
        let mut to = Snapshot::default();
        Seed::decode(&Seed::encode(&from)).unwrap().apply(&mut to);
        let (k, m) = (to.kb.unwrap(), to.mouse.unwrap());
        assert_eq!((k.effect, k.color, k.brightness), (Effect::Spectrum, [1, 2, 3], 90));
        assert_eq!((m.battery, m.polling, m.stages.stages), (77, 1000, vec![(800, 800)]));
        assert!(Seed::decode("zz").is_none() && Seed::decode("").is_none());
    }
}

#[cfg(test)]
mod keep_tests {
    use super::*;

    #[test]
    fn a_failed_read_keeps_the_last_value_or_says_it_is_unknown() {
        let (mut unread, mut failed) = (0, Vec::new());
        let bad = || Err::<u8, _>(anyhow!("busy"));
        assert_eq!(keep(Ok(5), Some(9), 0, UNREAD_BRIGHTNESS, "a", &mut unread, &mut failed), 5);
        assert_eq!(keep(bad(), Some(9), 0, UNREAD_BRIGHTNESS, "b", &mut unread, &mut failed), 9);
        assert_eq!((unread, failed.len()), (0, 1));
        assert_eq!(keep(bad(), None, 0, UNREAD_SLEEP, "c", &mut unread, &mut failed), 0);
        assert_eq!(unread, UNREAD_SLEEP);
        assert!(read_error("mouse", &failed).unwrap_err().to_string().contains("b, c"));
    }
}

#[cfg(test)]
mod retry_tests {
    use super::retry_delay;

    #[test]
    fn backs_off_to_a_minute() {
        let secs: Vec<u64> = [0, 1, 2, 3, 4, 5, 6, 1000].iter().map(|&a| retry_delay(a).as_secs()).collect();
        assert_eq!(secs, [2, 4, 8, 16, 32, 60, 60, 60]);
    }
}

#[cfg(test)]
mod finish_tests {
    use super::*;

    #[test]
    fn finish_runs_queued_jobs_first() {
        let s = spawn(true, Role::Popover);
        s.send(Job::KbBrightness(7));
        s.send(Job::MouseSleep(600));
        assert!(s.finish(Duration::from_secs(10)));
        let snap = s.get();
        assert_eq!((snap.kb.unwrap().brightness, snap.mouse.unwrap().sleep), (7, 600));
    }

    #[test]
    fn finish_gives_up_after_the_timeout() {
        let s = spawn(true, Role::Popover);
        s.send(Job::KbBrightness(7));
        assert!(!s.finish(Duration::from_millis(1)));
    }
}

#[cfg(test)]
mod level_tests {
    use super::level_alerts;
    #[test]
    fn levels_fire_once_and_rearm() {
        let lv = [50, 20];
        let (f, a) = level_alerts(60, false, &lv, &[]);
        assert_eq!((f, a.len()), (None, 0));
        let (f, a) = level_alerts(49, false, &lv, &a);
        assert_eq!(f, Some(50));
        let (f, a) = level_alerts(45, false, &lv, &a);
        assert_eq!(f, None);
        let (f, a) = level_alerts(10, false, &lv, &a);
        assert_eq!(f, Some(20));
        let (f, a) = level_alerts(15, true, &lv, &a);
        assert_eq!((f, a.len()), (None, 0));
        // Jumping past two levels at once announces only the lower one.
        assert_eq!(level_alerts(15, false, &lv, &[]).0, Some(20));
    }
}
