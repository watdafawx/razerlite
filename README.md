# RazerLite

[![CI](https://github.com/watdafawx/razerlite/actions/workflows/ci.yml/badge.svg)](https://github.com/watdafawx/razerlite/actions/workflows/ci.yml)

> Unofficial. Not affiliated with or endorsed by Razer Inc. "Razer", "Synapse", "Huntsman" and "Viper"
> are Razer's trademarks. Use at your own risk: it writes settings to your devices' onboard memory.

Download: [latest release](https://github.com/watdafawx/razerlite/releases/latest) (Windows 10/11, x64).

A small Synapse replacement for a **Razer Huntsman V2 Analog** keyboard and a **Viper V3 Pro** mouse.
Rust + egui, one 5.4 MB exe. Runs in the tray like Synapse: **12 MB RAM, 0% CPU** in the background
(Synapse: ~1.3 GB across 14 processes). All settings are saved to the devices' onboard memory.

## How it runs

- **Tray icon**: 1 click = quick popover, 2 clicks = full window, right-click = Open / Start with Windows / Quit.
  Tooltip shows the mouse battery; the icon gets an amber dot when it's low and goes grey when Synapse is blocking.
- **Each window is its own short-lived process** (`razerlite --window full|popover`). Closing it frees the GPU
  driver's memory (~90 MB), so the tray process stays tiny. The close button hides to tray (setting).
- **Start menu**: each tray start creates or refreshes a `RazerLite` shortcut, so it's there after the first run
  and after updates, and follows the exe if you move it.
- **Start with Windows**: HKCU Run key → `razerlite.exe --tray`. Toggle in Settings or the tray menu.
- **Low-battery notification**: Windows toast at the mouse's warning level (battery is read every 5 minutes).
  Opt in to extra alerts at 75/50/30/20/10/5% and a fully-charged alert in Settings.
- Single instance: launching again opens the window of the running copy.
- **Auto-update** from GitHub releases (setting). See [Updates and releases](#updates-and-releases).

## Settings file

`%APPDATA%\RazerLite\config.json` holds settings, macros and lighting layers. It's saved atomically
(temp file, then rename). If it can't be parsed (bad hand edit, damaged disk), RazerLite keeps a copy
as `config.broken-1.json` (`-2`, …; older copies are never overwritten), loads every setting, macro and
layer that still parses, and tells you once.

## Updates and releases

The updater installs a release only if `razerlite.exe` matches `SHA256SUMS.txt` **and**
`razerlite.exe.sig` is a valid ECDSA P-256 signature, for that tag, by the key whose public half
(`assets\update-key.pub`) is built into the exe. Unsigned or badly signed releases are not installed.
Installs of 0.1.3 and older only check the SHA-256; they update to the first signed release like any
other, and check signatures from then on.

Releasing (maintainer): bump the version in `Cargo.toml`, push a matching `v*` tag, and
`.github\workflows\release.yml` builds, signs and publishes. It needs the repository secret
`RAZERLITE_SIGNING_KEY` and fails without it. Set it once, from PowerShell:

```powershell
Get-Content -Raw "$env:USERPROFILE\.razerlite-signing\update-signing-key.pem" | gh secret set RAZERLITE_SIGNING_KEY --repo watdafawx/razerlite
```

Back that private key up and keep it out of git. If it's lost, a new one (`tools\gen-signing-key.ps1`)
is rejected by existing installs, which then need a manual download. Anyone who can push workflows or
tags to the repo can use the secret.

## Device images

The exe has **generic keyboard and mouse renders** built in (`assets\generic`, drawn by
`tools\render_devices.py` from the app's own key layout, so key hit areas line up).

Optional: use Razer's own product renders instead (Huntsman V2 Analog US layout, Viper V3 Pro black),
copied from the local Synapse cache (`%LOCALAPPDATA%\Razer\RazerAppEngine\User Data\Default\Service Worker\CacheStorage`).
They're Razer's images, so they're **not in git**: put `huntsman_v2_analog.png` and `viper_v3_pro.png` in
`assets\devices\` (next to the exe or in the repo) or `%APPDATA%\RazerLite\devices\`.
`RAZERLITE_GENERIC=1` forces the built-in renders.

The keyboard image is split into a grey base and a light layer tinted with the current lighting color
(Spectrum/Wave show the original rainbow image). Key hit areas are mapped onto it
(`ui/images.rs`: `KB_ORIGIN`, `KB_UNIT`). After changing the key layout, regenerate:
`cargo test dump_layout -- --ignored`, then `python tools/render_devices.py` (needs Pillow).

## Features

**Tray popover** (live art): mouse drawing fills with battery level (amber/red when low), DPI stage + polling
chips; keyboard outline glows in its current lighting color, brightness slider, effect chips, color swatches.

**Keyboard (Huntsman V2 Analog, PID 0x0266)**: Customize / Actuation / Lighting tabs on a drawn keyboard.
Drag to select keys (Alt+drag removes, click toggles, Ctrl+click adds).
- Actuation: press point (1.5–3.6 mm) and release point on one slider with two dots, per key; presets
  (Typing, Gaming = WASD shallower, Light touch, Deep). Normal + Hypershift layers are written together.
- Customize: remap keys to another key (+ Ctrl/Shift/Alt/Win), a mouse button, or disable; Standard/Hypershift.
- Debounce (press / release ms), polling rate (1000 / 500 / 125 Hz)
- Lighting: static, spectrum, wave, breathing, reactive, starlight, off; color, brightness, speed
- Lighting layers (software): stack effects, e.g. Ripple over Spectrum or Static. The tray app draws them and
  streams frames to the keyboard (~20 fps, nothing saved to onboard memory). Needs the tray app running and Synapse closed.
  Hover an effect or color to preview it on the drawn keyboard.

**Mouse (Viper V3 Pro, PID 0x00C1 dongle / 0x00C0 wired)**: Customize / Performance / Power tabs.
- Button remapping: all 8 buttons (left, right, wheel click, scroll up/down, back, forward, DPI), Standard and
  Hypershift layer. Mouse buttons, double click, any key + Ctrl/Shift/Alt/Win, turbo, media keys, DPI
  (cycle, up, down, stage, a DPI while held), sleep/wake, Hypershift, disable, macros.
  Saved on the mouse. RazerLite refuses a change that leaves no plain left click, reads every write back
  (and undoes it if it didn't stick), and has "Restore default buttons".
- DPI stages (1–5), active stage, polling rate 125–8000 Hz
- Battery and charging, sleep timer, low-battery warning level
- Game profiles (Performance tab): pick a running program or type its `.exe`; while it's in front the mouse uses
  the chosen DPI stage and polling rate, then goes back. The tray app reacts to window switches, it doesn't poll,
  and ignores quick alt-tabs (back after 2 s). DPI is set live without saving; the polling rate has no known live-only
  command, so it's written only when it differs.

**Macros**: record keys with delays (recorded / fixed 20 ms / none), edit, stored in
`%APPDATA%\RazerLite\config.json`. Ctrl, Shift, Alt and Win are recorded too. Assign one to a mouse button in
Viper V3 Pro > Customize: play 1 or more times, repeat while held, or toggle.
- The mouse has no macro memory. The button sends an unused key (F13–F24, 12 slots) and the **tray app** plays the macro.
  Without the tray app the button still sends that F-key, which most programs ignore.
- Keys the macro holds are released when it's stopped, when you quit RazerLite, and on the lock screen.
- Only real key presses start a macro, not ones other programs send. A keyboard with its own F13–F24 keys
  also starts the macro on that slot.
- Windows blocks macros in programs that run as administrator, unless RazerLite does too. Some games' anti-cheat
  ignores or forbids simulated keys.
- **Keyboard keys can't play macros**: writing macros to this keyboard is untested
  ([notes](docs/agents/macro-protocol.md)).

**Not yet**: onboard keyboard macros.

**Not available**: Rapid Trigger and Snap Tap. On the V2 Analog these run inside Synapse's software
(it reads the live analog stream and injects keys through its filter driver). The keyboard firmware
rejects the rapid-trigger commands that newer analog keyboards use.

Double typing fix without Rapid Trigger: give keys a release point well above the press point
(e.g. press 2.0 mm, release distance 0.4–0.5 mm), and/or set release debounce to 3–5 ms.

## Using it alongside Synapse

You don't need to uninstall Synapse. **Quit it from its tray icon** (right-click → Quit) and RazerLite can
read and change everything; the keyboard keeps typing normally.

- **Don't end Synapse in Task Manager.** Razer's input filter driver (`RZVIRTUAL` / `RZCONTROL` devices) routes
  keystrokes through Synapse; a killed Synapse leaves the keyboard dead until Synapse starts again:
  `"C:\Program Files\Razer\RazerAppEngine\RazerAppEngine.exe" --url-params=apps=synapse,chroma-app --launch-force-hidden=synapse,chroma-app --autoStart=1`
- While Synapse runs it handles your keys itself and, with its window open, sends the keyboard lighting frames
  nonstop, so keyboard reads/writes fail. The mouse works either way.
- To stop Synapse starting with Windows: Task Manager → Startup apps → disable Razer Synapse / Razer App Engine.
- Optional, once you're happy: uninstall Razer Synapse, Razer Chroma and Razer App Engine, then remove any
  leftover **Razer Control Device** entries in Device Manager (View → Devices by connection, tick "remove driver").

## Build

```
cargo build --release
```

## Dev: UI without devices, and driving the app

- `razerlite --demo` uses fake devices and writes nothing (settings go to `config.demo.json`).
- `razerlite --demo --dev-mcp --tray` also starts an HTTP MCP server on `127.0.0.1:47851/mcp`
  (env `RAZERLITE_MCP_PORT`). Tools: `open {mode}`, `close`, `ui_state`, `navigate {tab, sub}`,
  `screenshot` (PNG, also saved to `%TEMP%\razerlite-shot.png`), `click`, `hover`, `drag`, `key`, `type`,
  `scroll`, `macro_press {slot, down}` (as if the mouse sent F13–F24), plus all device tools below. The tray process answers `open` and forwards window tools to the
  window process on port+1. With the dev server on, the popover doesn't close on focus loss.
  Requests from browser pages are refused unless the `Origin` host is exactly `localhost` or `127.0.0.1`.
- Demo mode shows macros and game switches but doesn't listen for the macro keys. Debug builds do with
  `RAZERLITE_TEST_INJECTED=1`, which also accepts simulated key presses.
- `RAZERLITE_LOG=1` logs tray events and panics to `%TEMP%\razerlite.log`.
- Fast builds: `cargo build --profile fast` (~10 s incremental) → `target\fast\razerlite.exe`.

## Device MCP server

`razerlite.exe --mcp` runs a stdio MCP server (no window). Register it with Claude Code:

```
claude mcp add razerlite -- C:\path\to\razerlite.exe --mcp
```

Tools: `list_interfaces`, `state`, `kb_keys`, `kb_set_actuation`, `kb_set_debounce`, `kb_set_polling`,
`kb_set_brightness`, `kb_set_effect`, `mouse_set_dpi`, `mouse_set_polling`, `mouse_set_sleep`,
`mouse_set_low_battery`, `mouse_buttons`, `mouse_set_button`, `mouse_reset_buttons`, and `raw` (send any 90-byte
report; writes need `allow_write`; calibration class 0xFE, bootloader/reset IDs and mouse button writes are blocked).

## Protocol notes

Razer 90-byte feature report: `[status, txn, remaining(2), proto, size, class, id, args[80], xor(2..88), 0]`.
Keyboard control interface: MI_03 (usage page 0x0C). Mouse: MI_00 (usage page 0x01, usage 0x02).

| What | Get | Set | Payload |
|---|---|---|---|
| Key assignment (incl. actuation) | `02:92` | `02:12` | `[profile, keyId, mode, press, release, fnType, fnLen, fnData…]`, press/release byte = mm × 255/3.6, `ff` = default |
| Debounce | `02:82` | `02:02` | `[pressDebounce, pressMask, releaseDebounce, releaseMask]` ms |
| Profiles | `05:81` list, `05:84` active | | |
| KB polling | `00:85` | `00:05` | 1=1000, 2=500, 8=125 Hz |
| Lighting | `0f:82` | `0f:02` | `[1, 0, effect, …]` (OpenRazer extended matrix) |
| Brightness | `0f:84` | `0f:04` | `[1, 0, value]` |
| Mouse DPI | `04:85` | `04:05` | `[1, xHi, xLo, yHi, yLo, 0, 0]`; first byte 0 = live only, not saved |
| Mouse buttons | `02:8c` | `02:0c` | `[1, button, layer, fnType, fnLen, fnData(5)]`, codes in `src/mouse_buttons.rs` |
| DPI stages | `04:86` | `04:06` | `[1, active, count, {id, x(2), y(2), 0, 0}…]` |
| Mouse polling | `00:c0` | `00:40` | `[0, code]` 1=8k 2=4k 4=2k 8=1k 0x10=500 0x20=250 0x40=125 |
| Battery / charging | `07:80` / `07:84` | | `args[1]` 0–255 |
| Sleep | `07:83` | `07:03` | seconds, u16 BE |
| Low battery | `07:81` | `07:01` | 0–255 |

Key IDs follow the Razer matrix (W=18, A=31, S=32, D=33); full table in `src/keymap.rs`.
All of this was read out of Synapse 4's own device code (cached JS in `%LOCALAPPDATA%\Razer\RazerAppEngine`).

The mouse button and live DPI commands come from [freenapse](https://github.com/MatthewSaintBull/freenapse) (MIT, see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)).
