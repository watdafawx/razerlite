//! Huntsman V2 Analog (ANSI, full size) layout with Razer firmware key IDs.
//! IDs come from Synapse's key table (inputID -> fwID).

pub struct Key {
    pub label: &'static str,
    pub id: u8,
    /// width in key units (1.0 = normal key)
    pub w: f32,
    /// height in rows (numpad + and Enter are 2)
    pub h: f32,
}

const fn k(label: &'static str, id: u8, w: f32) -> Key {
    Key { label, id, w, h: 1.0 }
}
const fn tall(label: &'static str, id: u8) -> Key {
    Key { label, id, w: 1.0, h: 2.0 }
}

/// id 0 = spacer (no key)
#[rustfmt::skip] // compact key grid: keep rows as written
pub const ROWS: &[&[Key]] = &[
    &[
        k("Esc", 110, 1.0), k("", 0, 1.0),
        k("F1", 112, 1.0), k("F2", 113, 1.0), k("F3", 114, 1.0), k("F4", 115, 1.0), k("", 0, 0.5),
        k("F5", 116, 1.0), k("F6", 117, 1.0), k("F7", 118, 1.0), k("F8", 119, 1.0), k("", 0, 0.5),
        k("F9", 120, 1.0), k("F10", 121, 1.0), k("F11", 122, 1.0), k("F12", 123, 1.0), k("", 0, 0.25),
        k("PrSc", 124, 1.0), k("ScLk", 125, 1.0), k("Paus", 126, 1.0),
    ],
    &[
        k("`", 1, 1.0), k("1", 2, 1.0), k("2", 3, 1.0), k("3", 4, 1.0), k("4", 5, 1.0), k("5", 6, 1.0),
        k("6", 7, 1.0), k("7", 8, 1.0), k("8", 9, 1.0), k("9", 10, 1.0), k("0", 11, 1.0), k("-", 12, 1.0),
        k("=", 13, 1.0), k("Bksp", 15, 2.0), k("", 0, 0.25),
        k("Ins", 75, 1.0), k("Home", 80, 1.0), k("PgUp", 85, 1.0), k("", 0, 0.25),
        k("Num", 90, 1.0), k("/", 95, 1.0), k("*", 100, 1.0), k("-", 105, 1.0),
    ],
    &[
        k("Tab", 16, 1.5), k("Q", 17, 1.0), k("W", 18, 1.0), k("E", 19, 1.0), k("R", 20, 1.0), k("T", 21, 1.0),
        k("Y", 22, 1.0), k("U", 23, 1.0), k("I", 24, 1.0), k("O", 25, 1.0), k("P", 26, 1.0), k("[", 27, 1.0),
        k("]", 28, 1.0), k("\\", 29, 1.5), k("", 0, 0.25),
        k("Del", 76, 1.0), k("End", 81, 1.0), k("PgDn", 86, 1.0), k("", 0, 0.25),
        k("7", 91, 1.0), k("8", 96, 1.0), k("9", 101, 1.0), tall("+", 106),
    ],
    &[
        k("Caps", 30, 1.75), k("A", 31, 1.0), k("S", 32, 1.0), k("D", 33, 1.0), k("F", 34, 1.0), k("G", 35, 1.0),
        k("H", 36, 1.0), k("J", 37, 1.0), k("K", 38, 1.0), k("L", 39, 1.0), k(";", 40, 1.0), k("'", 41, 1.0),
        k("Enter", 43, 2.25), k("", 0, 3.5),
        k("4", 92, 1.0), k("5", 97, 1.0), k("6", 102, 1.0),
    ],
    &[
        k("Shift", 44, 2.25), k("Z", 46, 1.0), k("X", 47, 1.0), k("C", 48, 1.0), k("V", 49, 1.0), k("B", 50, 1.0),
        k("N", 51, 1.0), k("M", 52, 1.0), k(",", 53, 1.0), k(".", 54, 1.0), k("/", 55, 1.0), k("Shift", 57, 2.75),
        k("", 0, 1.25), k("Up", 83, 1.0), k("", 0, 1.25),
        k("1", 93, 1.0), k("2", 98, 1.0), k("3", 103, 1.0), tall("Enter", 108),
    ],
    &[
        k("Ctrl", 58, 1.25), k("Win", 127, 1.25), k("Alt", 60, 1.25), k("Space", 61, 6.25),
        k("Alt", 62, 1.25), k("Fn", 59, 1.25), k("Menu", 129, 1.25), k("Ctrl", 64, 1.25), k("", 0, 0.25),
        k("Left", 79, 1.0), k("Down", 84, 1.0), k("Right", 89, 1.0), k("", 0, 0.25),
        k("0", 99, 2.0), k(".", 104, 1.0),
    ],
];

pub fn all_ids() -> Vec<u8> {
    ROWS.iter().flat_map(|r| r.iter()).filter(|k| k.id != 0).map(|k| k.id).collect()
}

pub const WASD: [u8; 4] = [18, 31, 32, 33];
/// Firmware id of the Fn key. Never remapped.
pub const FN_KEY: u8 = 59;

pub fn label(id: u8) -> &'static str {
    ROWS.iter().flat_map(|r| r.iter()).find(|k| k.id == id).map(|k| k.label).unwrap_or("?")
}

/// Default USB HID usage (page 7) for each firmware key id.
#[rustfmt::skip] // compact lookup table: keep rows as written
pub fn default_hid(id: u8) -> Option<u8> {
    Some(match id {
        1 => 53, 2 => 30, 3 => 31, 4 => 32, 5 => 33, 6 => 34, 7 => 35, 8 => 36, 9 => 37, 10 => 38,
        11 => 39, 12 => 45, 13 => 46, 15 => 42, 16 => 43, 17 => 20, 18 => 26, 19 => 8, 20 => 21,
        21 => 23, 22 => 28, 23 => 24, 24 => 12, 25 => 18, 26 => 19, 27 => 47, 28 => 48, 29 => 49,
        30 => 57, 31 => 4, 32 => 22, 33 => 7, 34 => 9, 35 => 10, 36 => 11, 37 => 13, 38 => 14,
        39 => 15, 40 => 51, 41 => 52, 42 => 50, 43 => 40, 44 => 225, 45 => 100, 46 => 29, 47 => 27,
        48 => 6, 49 => 25, 50 => 5, 51 => 17, 52 => 16, 53 => 54, 54 => 55, 55 => 56, 57 => 229,
        58 => 224, 60 => 226, 61 => 44, 62 => 230, 64 => 228, 75 => 73, 76 => 76, 79 => 80,
        80 => 74, 81 => 77, 83 => 82, 84 => 81, 85 => 75, 86 => 78, 89 => 79, 90 => 83, 91 => 95,
        92 => 92, 93 => 89, 95 => 84, 96 => 96, 97 => 93, 98 => 90, 99 => 98, 100 => 85, 101 => 97,
        102 => 94, 103 => 91, 104 => 99, 105 => 86, 106 => 87, 108 => 88, 110 => 41, 112 => 58,
        113 => 59, 114 => 60, 115 => 61, 116 => 62, 117 => 63, 118 => 64, 119 => 65, 120 => 66,
        121 => 67, 122 => 68, 123 => 69, 124 => 70, 125 => 71, 126 => 72, 127 => 227, 129 => 101,
        _ => return None,
    })
}

/// Name for a HID usage, using the key that produces it by default.
pub fn hid_name(hid: u8) -> String {
    for r in ROWS {
        for k in r.iter() {
            if k.id != 0 && default_hid(k.id) == Some(hid) {
                return k.label.to_string();
            }
        }
    }
    format!("0x{hid:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_known() {
        let ids = all_ids();
        let mut seen = std::collections::HashSet::new();
        for id in &ids {
            assert!(seen.insert(*id), "duplicate key id {id}");
            if *id != FN_KEY {
                assert!(default_hid(*id).is_some(), "no HID usage for key {id}");
            }
        }
        assert_eq!(ids.len(), 104, "full-size ANSI board");
    }

    #[test]
    fn wasd_matches_hid() {
        assert_eq!(WASD.map(|k| default_hid(k).unwrap()), [26, 4, 22, 7]);
        assert_eq!(hid_name(26), "W");
    }
}
