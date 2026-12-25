//! Viper V3 Pro button assignments (`02:0C` set, `02:8C` get), stored on the mouse.
//!
//! Report arguments: `[profile, button, layer, type, length, data[5]]`, data size 10.
//! The function codes and button codes are adapted from freenapse (`src/device.rs`),
//! MIT License, Copyright (c) 2026 MatthewSaintbull,
//! <https://github.com/MatthewSaintBull/freenapse> (see THIRD_PARTY_NOTICES.md).
//!
//! Safety: every write goes through [`set`] or [`reset`]. They refuse a change that would leave
//! the Standard layer without a left click, read the result back, and undo it if it didn't stick.

use crate::keymap;
use crate::proto::{Cmd, cmd, transact};
use anyhow::{Result, anyhow, bail};
use hidapi::HidDevice;
use std::collections::HashMap;

const SET: Cmd = cmd(10, 0x02, 0x0c);
const GET: Cmd = cmd(10, 0x02, 0x8c);
/// The mouse holds one onboard profile.
const PROFILE: u8 = 1;

pub const STANDARD: u8 = 0;
pub const HYPERSHIFT: u8 = 1;

/// Function bytes: `[type, length, data[5]]`.
pub type Raw = [u8; 7];

pub struct Button {
    pub name: &'static str,
    /// Name used by the MCP tools
    pub key: &'static str,
    pub code: u8,
    pub default: BtnFn,
}

pub const LEFT: u8 = 1;
pub const DPI_BUTTON: u8 = 0x60;
const fn click(name: &'static str, key: &'static str, code: u8) -> Button {
    Button { name, key, code, default: BtnFn::Mouse(code) }
}
pub const BUTTONS: [Button; 8] = [
    click("Left button", "left", LEFT),
    click("Right button", "right", 2),
    click("Wheel click", "middle", 3),
    click("Side back", "back", 4),
    click("Side forward", "forward", 5),
    click("Scroll up", "scroll_up", 9),
    click("Scroll down", "scroll_down", 10),
    Button { name: "DPI button", key: "dpi", code: DPI_BUTTON, default: BtnFn::DpiCycle },
];
/// Buttons that can be held down, so they can stand in for the left button.
const CLICKERS: [u8; 5] = [1, 2, 3, 4, 5];

pub const NO_LEFT_CLICK: &str = "This would leave the mouse without a left click. Put Left click on another button first.";

/// First and last HID usage of F13..F24. Macros use these keys as carriers.
pub const HID_F13: u8 = 0x68;
pub const HID_F24: u8 = 0x73;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtnFn {
    Disabled,
    /// See `device::MOUSE_BUTTONS`
    Mouse(u8),
    DoubleClick,
    TurboMouse {
        button: u8,
        interval_ms: u16,
    },
    /// HID usage + modifier bits (1 ctrl, 2 shift, 4 alt, 8 win)
    Key {
        hid: u8,
        mods: u8,
    },
    TurboKey {
        hid: u8,
        mods: u8,
        interval_ms: u16,
    },
    /// USB consumer usage
    Media(u16),
    Power(u8),
    DpiUp,
    DpiDown,
    DpiCycle,
    /// Jump to a stage, 1-based
    DpiStage(u8),
    /// This DPI while the button is held
    DpiHold(u16),
    Hypershift,
    /// Something this app doesn't know. Kept as is.
    Other(Raw),
}

impl BtnFn {
    pub fn encode(self) -> Raw {
        let be = u16::to_be_bytes;
        match self {
            BtnFn::Disabled => [0; 7],
            BtnFn::Mouse(b) => [0x01, 1, b, 0, 0, 0, 0],
            BtnFn::Key { hid, mods } => [0x02, 2, mods, hid, 0, 0, 0],
            BtnFn::DpiUp => [0x06, 1, 0x01, 0, 0, 0, 0],
            BtnFn::DpiDown => [0x06, 1, 0x02, 0, 0, 0, 0],
            BtnFn::DpiStage(n) => [0x06, 2, 0x03, n, 0, 0, 0],
            BtnFn::DpiHold(d) => [0x06, 5, 0x05, be(d)[0], be(d)[1], be(d)[0], be(d)[1]],
            BtnFn::DpiCycle => [0x06, 1, 0x06, 0, 0, 0, 0],
            BtnFn::Power(c) => [0x09, 1, c, 0, 0, 0, 0],
            BtnFn::Media(u) => [0x0a, 2, be(u)[0], be(u)[1], 0, 0, 0],
            BtnFn::DoubleClick => [0x0b, 1, 1, 0, 0, 0, 0],
            BtnFn::Hypershift => [0x0c, 1, 1, 0, 0, 0, 0],
            BtnFn::TurboKey { hid, mods, interval_ms: i } => [0x0d, 4, mods, hid, be(i)[0], be(i)[1], 0],
            BtnFn::TurboMouse { button, interval_ms: i } => [0x0e, 3, button, be(i)[0], be(i)[1], 0, 0],
            BtnFn::Other(r) => r,
        }
    }

    pub fn decode(r: Raw) -> Self {
        let w = |i: usize| u16::from_be_bytes([r[i], r[i + 1]]);
        let f = match r[0] {
            0x00 => BtnFn::Disabled,
            0x01 => BtnFn::Mouse(r[2]),
            0x02 => BtnFn::Key { mods: r[2], hid: r[3] },
            0x06 => match r[2] {
                0x01 => BtnFn::DpiUp,
                0x02 => BtnFn::DpiDown,
                0x03 => BtnFn::DpiStage(r[3]),
                0x05 => BtnFn::DpiHold(w(3)),
                0x06 => BtnFn::DpiCycle,
                _ => BtnFn::Other(r),
            },
            0x09 => BtnFn::Power(r[2]),
            0x0a => BtnFn::Media(w(2)),
            0x0b => BtnFn::DoubleClick,
            0x0c => BtnFn::Hypershift,
            0x0d => BtnFn::TurboKey { mods: r[2], hid: r[3], interval_ms: w(4) },
            0x0e => BtnFn::TurboMouse { button: r[2], interval_ms: w(3) },
            _ => BtnFn::Other(r),
        };
        // Anything that wouldn't be written back byte for byte stays raw (e.g. a clutch with x != y).
        if f.encode() == r { f } else { BtnFn::Other(r) }
    }

    /// Macro slot (0..12) when this is one of the carrier keys F13..F24.
    pub fn macro_slot(self) -> Option<u8> {
        match self {
            BtnFn::Key { hid, mods: 0 } if (HID_F13..=HID_F24).contains(&hid) => Some(hid - HID_F13),
            _ => None,
        }
    }
    pub fn macro_carrier(slot: u8) -> Self {
        BtnFn::Key { hid: HID_F13 + slot.min(HID_F24 - HID_F13), mods: 0 }
    }
}

pub fn button(code: u8) -> Option<&'static Button> {
    BUTTONS.iter().find(|b| b.code == code)
}

pub fn key_name(hid: u8) -> String {
    match hid {
        HID_F13..=HID_F24 => format!("F{}", 13 + hid - HID_F13),
        _ => keymap::hid_name(hid),
    }
}

// ---------------------------------------------------------------- device access

/// Where assignments live. The real mouse, or a table in demo mode and tests.
pub trait ButtonIo {
    fn get(&mut self, button: u8, layer: u8) -> Result<Raw>;
    fn set(&mut self, button: u8, layer: u8, f: Raw) -> Result<()>;
}

fn set_args(button: u8, layer: u8, f: Raw) -> [u8; 10] {
    let mut a = [0u8; 10];
    a[..3].copy_from_slice(&[PROFILE, button, layer]);
    a[3..].copy_from_slice(&f);
    a
}

/// Function bytes of a `02:8C` reply. The layer byte is not checked: the Viper V3 Pro
/// (firmware 1.11) answers 1 there for profile 1, whatever layer was asked for.
fn parse_get(button: u8, args: &[u8]) -> Result<Raw> {
    if args[0] != PROFILE || args[1] != button {
        bail!("button {button:#04x}: reply mismatch");
    }
    Ok(args[3..10].try_into().unwrap())
}

impl ButtonIo for &HidDevice {
    fn get(&mut self, button: u8, layer: u8) -> Result<Raw> {
        parse_get(button, transact(self, GET, &[PROFILE, button, layer], None)?.args())
    }
    fn set(&mut self, button: u8, layer: u8, f: Raw) -> Result<()> {
        transact(self, SET, &set_args(button, layer, f), None).map(|_| ())
    }
}

/// (button code, layer) -> function
pub type Table = HashMap<(u8, u8), BtnFn>;

pub fn default_table() -> Table {
    BUTTONS.iter().flat_map(|b| [((b.code, STANDARD), b.default), ((b.code, HYPERSHIFT), b.default)]).collect()
}

/// Demo mode and tests.
impl ButtonIo for &mut Table {
    fn get(&mut self, button: u8, layer: u8) -> Result<Raw> {
        Table::get(self, &(button, layer)).map(|f| f.encode()).ok_or_else(|| anyhow!("no such button"))
    }
    fn set(&mut self, button: u8, layer: u8, f: Raw) -> Result<()> {
        self.insert((button, layer), BtnFn::decode(f));
        Ok(())
    }
}

pub fn read_all(mut io: impl ButtonIo) -> Result<Table> {
    let mut t = Table::new();
    for b in &BUTTONS {
        for layer in [STANDARD, HYPERSHIFT] {
            t.insert((b.code, layer), BtnFn::decode(io.get(b.code, layer)?));
        }
    }
    Ok(t)
}

/// Would some button still be a plain left click after this change? `get` gives the current
/// Standard-layer function (None = unknown, counts as no left click).
pub fn keeps_left_click(button: u8, layer: u8, f: BtnFn, get: impl Fn(u8) -> Option<BtnFn>) -> bool {
    layer != STANDARD || CLICKERS.iter().any(|&b| if b == button { f == BtnFn::Mouse(LEFT) } else { get(b) == Some(BtnFn::Mouse(LEFT)) })
}

/// Assign one button, then read both of its layers back. On a mismatch the old functions are restored.
pub fn set(mut io: impl ButtonIo, code: u8, layer: u8, f: BtnFn) -> Result<()> {
    if button(code).is_none() || layer > HYPERSHIFT {
        bail!("no such button");
    }
    // Ask the mouse, not our cached state: another program may have changed it.
    let mut now = HashMap::new();
    if layer == STANDARD && !(f == BtnFn::Mouse(LEFT) && CLICKERS.contains(&code)) {
        for b in CLICKERS.into_iter().filter(|&b| b != code) {
            now.insert(b, BtnFn::decode(io.get(b, STANDARD)?));
        }
    }
    if !keeps_left_click(code, layer, f, |b| now.get(&b).copied()) {
        bail!(NO_LEFT_CLICK);
    }
    write_checked(&mut io, code, layer, f.encode())
}

fn write_checked(io: &mut impl ButtonIo, code: u8, layer: u8, new: Raw) -> Result<()> {
    let old = [io.get(code, STANDARD)?, io.get(code, HYPERSHIFT)?];
    if old[layer as usize] == new {
        return Ok(()); // spare the flash
    }
    let mut want = old;
    want[layer as usize] = new;
    let wrote = io.set(code, layer, new);
    let got = [io.get(code, STANDARD), io.get(code, HYPERSHIFT)];
    if wrote.is_ok() && got.iter().zip(&want).all(|(g, w)| g.as_ref().is_ok_and(|g| g == w)) {
        return Ok(());
    }
    // Undo whatever happened, Standard layer first.
    for l in [STANDARD, HYPERSHIFT] {
        if got[l as usize].as_ref().ok() != Some(&old[l as usize]) {
            let _ = io.set(code, l, old[l as usize]);
        }
    }
    let name = button(code).map(|b| b.name).unwrap_or("button");
    match wrote {
        Err(e) => Err(e.context(format!("{name} not saved"))),
        Ok(()) => Err(anyhow!("{name}: the mouse didn't store the change, so it was undone")),
    }
}

/// Factory functions on both layers. The left button goes first, so an interrupted
/// reset still leaves a working left click.
pub fn reset(mut io: impl ButtonIo) -> Result<()> {
    let mut failed = Vec::new();
    for layer in [STANDARD, HYPERSHIFT] {
        for b in &BUTTONS {
            let want = b.default.encode();
            if io.get(b.code, layer).is_ok_and(|r| r == want) {
                continue;
            }
            let ok = io.set(b.code, layer, want).is_ok() && io.get(b.code, layer).is_ok_and(|r| r == want);
            if !ok {
                if b.code == LEFT && layer == STANDARD {
                    bail!("the left button could not be restored, nothing else was changed. Try again.");
                }
                failed.push(b.name);
            }
        }
    }
    if failed.is_empty() { Ok(()) } else { bail!("not restored: {}. Try again.", failed.join(", ")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::build;

    const L: BtnFn = BtnFn::Mouse(LEFT);
    const KEY_A: BtnFn = BtnFn::Key { hid: 4, mods: 0 };

    /// Expected bytes come from freenapse's constructors and its golden reports.
    #[test]
    fn encoding_matches_freenapse() {
        let cases: [(BtnFn, Raw); 15] = [
            (BtnFn::Disabled, [0, 0, 0, 0, 0, 0, 0]),
            (BtnFn::Mouse(4), [0x01, 1, 4, 0, 0, 0, 0]),
            (BtnFn::Key { hid: 0x06, mods: 1 }, [0x02, 2, 0x01, 0x06, 0, 0, 0]),
            (BtnFn::Media(0x00cd), [0x0a, 2, 0x00, 0xcd, 0, 0, 0]),
            (BtnFn::DpiUp, [0x06, 1, 0x01, 0, 0, 0, 0]),
            (BtnFn::DpiDown, [0x06, 1, 0x02, 0, 0, 0, 0]),
            (BtnFn::DpiStage(3), [0x06, 2, 0x03, 3, 0, 0, 0]),
            (BtnFn::DpiCycle, [0x06, 1, 0x06, 0, 0, 0, 0]),
            (BtnFn::DpiHold(788), [0x06, 5, 0x05, 0x03, 0x14, 0x03, 0x14]),
            (BtnFn::Hypershift, [0x0c, 1, 1, 0, 0, 0, 0]),
            (BtnFn::DoubleClick, [0x0b, 1, 1, 0, 0, 0, 0]),
            (BtnFn::TurboMouse { button: 1, interval_ms: 100 }, [0x0e, 3, 1, 0, 100, 0, 0]),
            (BtnFn::TurboKey { hid: 4, mods: 2, interval_ms: 500 }, [0x0d, 4, 2, 4, 0x01, 0xf4, 0]),
            (BtnFn::Power(0x82), [0x09, 1, 0x82, 0, 0, 0, 0]),
            // Macro slot 1 is F14, a plain key.
            (BtnFn::macro_carrier(1), [0x02, 2, 0, 0x69, 0, 0, 0]),
        ];
        for (f, raw) in cases {
            assert_eq!(f.encode(), raw, "{f:?}");
            assert_eq!(BtnFn::decode(raw), f);
        }
    }

    /// freenapse tests/golden.rs, without its leading report-id byte and with its transaction id.
    #[test]
    fn reports_match_freenapse_golden() {
        let hex = |r: [u8; 90]| r.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let golden = |head: &str, crc: &str| format!("{head}{}{crc}00", "0".repeat(176 - head.len()));
        let mut r = build(SET, &set_args(4, STANDARD, BtnFn::DpiUp.encode()), None);
        r[1] = 0x1f;
        assert_eq!(hex(r), golden("001f0000000a020c010400060101", "07"));
        let mut r = build(SET, &set_args(5, HYPERSHIFT, BtnFn::Key { hid: 6, mods: 1 }.encode()), None);
        r[1] = 0x1f;
        assert_eq!(hex(r), golden("001f0000000a020c01050102020106", "06"));
        let mut r = build(GET, &[PROFILE, 4, STANDARD], None);
        r[1] = 0x1f;
        assert_eq!(hex(r), golden("001f0000000a028c0104", "81"));
    }

    /// Replies read from a real Viper V3 Pro (firmware 1.11), layer 0 requested.
    #[test]
    fn parses_real_replies() {
        let left = parse_get(1, &[1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0]).unwrap();
        assert_eq!(BtnFn::decode(left), L);
        let dpi = parse_get(0x60, &[1, 0x60, 1, 6, 1, 6, 0, 0, 0, 0, 0]).unwrap();
        assert_eq!(BtnFn::decode(dpi), BtnFn::DpiCycle);
        assert!(parse_get(2, &[1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0]).is_err());
    }

    #[test]
    fn unknown_functions_survive() {
        for raw in [[0x12, 1, 1, 0, 0, 0, 0], [0x06, 5, 0x05, 1, 0x90, 3, 0x20], [0x07, 1, 4, 0, 0, 0, 0]] {
            assert_eq!(BtnFn::decode(raw), BtnFn::Other(raw));
            assert_eq!(BtnFn::decode(raw).encode(), raw);
        }
    }

    #[test]
    fn macro_slots_are_f13_to_f24() {
        assert_eq!(BtnFn::macro_carrier(0), BtnFn::Key { hid: 0x68, mods: 0 });
        assert_eq!(BtnFn::macro_carrier(11), BtnFn::Key { hid: 0x73, mods: 0 });
        assert_eq!(BtnFn::macro_carrier(11).macro_slot(), Some(11));
        assert_eq!(BtnFn::Key { hid: 0x68, mods: 1 }.macro_slot(), None);
        assert_eq!(KEY_A.macro_slot(), None);
        assert_eq!((key_name(0x68), key_name(0x73)), ("F13".into(), "F24".into()));
    }

    #[test]
    fn left_click_can_move_but_not_vanish() {
        let mut t = default_table();
        for f in [BtnFn::Disabled, KEY_A, BtnFn::DoubleClick, BtnFn::TurboMouse { button: 1, interval_ms: 100 }, BtnFn::Mouse(2)] {
            assert!(set(&mut t, LEFT, STANDARD, f).is_err(), "{f:?}");
        }
        assert_eq!(t, default_table(), "refused writes change nothing");
        // The wheel and the DPI button can't stand in for a left click.
        set(&mut t, 9, STANDARD, L).unwrap();
        set(&mut t, DPI_BUTTON, STANDARD, L).unwrap();
        assert!(set(&mut t, LEFT, STANDARD, KEY_A).is_err());
        // Left-handed swap: right becomes left first.
        set(&mut t, 2, STANDARD, L).unwrap();
        set(&mut t, LEFT, STANDARD, BtnFn::Mouse(2)).unwrap();
        assert!(set(&mut t, 2, STANDARD, BtnFn::Mouse(2)).is_err(), "now the only left click");
        // The second layer is only active while Hypershift is held.
        set(&mut t, 2, HYPERSHIFT, BtnFn::Disabled).unwrap();
        reset(&mut t).unwrap();
        assert_eq!(t, default_table());
    }

    /// A mouse that ignores the layer byte, or drops writes.
    struct Bad {
        t: Table,
        merge_layers: bool,
        writes: Vec<(u8, u8)>,
    }
    impl ButtonIo for &mut Bad {
        fn get(&mut self, b: u8, l: u8) -> Result<Raw> {
            Ok(self.t[&(b, l)].encode())
        }
        fn set(&mut self, b: u8, l: u8, f: Raw) -> Result<()> {
            self.writes.push((b, l));
            if self.merge_layers {
                self.t.insert((b, 0), BtnFn::decode(f));
                self.t.insert((b, 1), BtnFn::decode(f));
            }
            Ok(())
        }
    }

    #[test]
    fn a_write_that_does_not_stick_is_undone() {
        let mut m = Bad { t: default_table(), merge_layers: true, writes: vec![] };
        let e = set(&mut m, 1, HYPERSHIFT, KEY_A).unwrap_err().to_string();
        assert!(e.contains("undone"), "{e}");
        assert_eq!(m.t, default_table(), "the left click is back");
        let mut m = Bad { t: default_table(), merge_layers: false, writes: vec![] };
        assert!(set(&mut m, 4, STANDARD, KEY_A).is_err());
        assert_eq!(m.t, default_table());
    }

    #[test]
    fn unchanged_buttons_are_not_written() {
        let mut m = Bad { t: default_table(), merge_layers: true, writes: vec![] };
        set(&mut m, 4, STANDARD, BtnFn::Mouse(4)).unwrap();
        reset(&mut m).unwrap();
        assert!(m.writes.is_empty());
    }

    #[test]
    fn reset_restores_left_first() {
        let mut m = Bad { t: BUTTONS.iter().flat_map(|b| [((b.code, 0), KEY_A), ((b.code, 1), KEY_A)]).collect(), merge_layers: true, writes: vec![] };
        reset(&mut m).unwrap();
        assert_eq!(m.writes[0], (LEFT, STANDARD));
        assert_eq!(m.t, default_table());
    }
}
