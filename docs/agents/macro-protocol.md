# Onboard macros and macro key assignment

Research notes from public code. Nothing here was sent to a real device by this repo, except where noted.

Sources (read on 2026-12-25; paths below are relative to each repo):

| Tag | Repo | Commit | License |
|---|---|---|---|
| SB | <https://github.com/infinityInfinite/secbird> | `9353e237f30f1910955b73c63b1d7927d36577ac` | MIT OR Apache-2.0 |
| FN | <https://github.com/MatthewSaintBull/freenapse> | `295771690dba4a7ab078297b9306d871a56f403c` | MIT |

## Answer for the Huntsman V2 Analog (`1532:0266`)

| Question | State |
|---|---|
| Has macro memory? | **Yes, by its own reply.** One owner's read-only report, firmware 1.06 (SB [issue #30](https://github.com/infinityInfinite/secbird/issues/30)) |
| Macro upload commands | Public. Verified on **mice**, never written to this keyboard |
| Reading key assignments | `02:8D` answered on this keyboard (same report). `02:92` is what this repo uses |
| Binding a key to a macro | Function codes public, verified on mouse buttons. **Never tried** on this keyboard's keys |
| Macro plays with no software running | **Unknown** on this keyboard |

The report's replies (GET only):

```
06:8E  FF FF 00 06 FF F0 00 06 FA 78 00 00 00 00   max id 65535, 458736 bytes total, 457336 free, 0 recyclable
06:80  00 00                                       0 macros
02:8D  00 1F 00 02 02 00 04 ...                    live slot, key 31 (A), normal layer: key 'a'
```

1400 bytes are in use although the macro count is 0. Unexplained.

SB's README lists this keyboard as "basic settings work" and does not claim macros on it. SB
says macros are verified on the Basilisk V3 (`README.md`, "Features").

## Report envelope

The same 90-byte report as `src/proto.rs`. Class `0x06` is macro memory; `id | 0x80` is the
GET form. SB talks to `0266` with transaction id `0x1F` (`crates/secbird-core/devices.json`);
this repo cycles 0..31. All multi-byte fields are big-endian unless noted.

## Macro memory commands (class `0x06`)

SB: `crates/secbird-core/src/commands.rs`, `macros.rs`. FN: `src/macros.rs`, `src/device.rs`.

| Operation | class:id | Data size | Arguments → reply |
|---|---|---|---|
| Storage info | `06:8E` | `0x0E` | → `maxId u16, total u32, free u32, recyclable u32` |
| Macro count | `06:80` | `0x02` | → `count u16` |
| Macro id list | `06:8B` | SB `2n+4` (n ≤ 32), FN `0x50` | `offset u16` → `offset u16, count u16, id u16 …` |
| Allocate (creates the macro) | `06:08` | `0x06` | `id u16, size u32` |
| Data size | `06:88` | `0x06` | `id u16` → `id u16, size u32` |
| Write header | `06:0C` (SB) / `06:04` (FN) | `6+n` | `id u16, offset u16, total u16 = 250, bytes[n ≤ 64]` |
| Read header | `06:8C` (SB) / `06:84` (FN) | SB `n+6`, FN `0x50` | `id u16, offset u16` → `id u16, offset u16, size u16, bytes` |
| Write data | `06:09` | `7+n` | `id u16, offset u32, n u8, bytes[n ≤ 72]` |
| Read data | `06:89` | SB `n+7`, FN `0x50` | `id u16, offset u32, n u8` → same header, then bytes |
| Delete | `06:03` | `0x02` | `id u16` |

FN also defines a bare create, `06:02 [id u16]`, which its write path does not call.

**The two projects disagree on the header command ids** (`0x0C` vs `0x04`). Both say they
took it from Synapse or tested it. Neither has been tried on `0266`; probe the read form of
both before writing.

### Write order

1. `06:8E`: check free space. A macro costs `ceil((len + 256) / 256) * 256` bytes.
2. `06:80` / `06:8B`: pick an unused id, starting at 1.
3. `06:08`: allocate.
4. Header, 250 bytes in chunks of 64.
5. Data in chunks of 72.
6. Read the data back and compare. On failure, delete the macro.

FN waits 10 ms between packets. SB uses a longer retry window for flash writes (about 2 s,
`device.rs`) and rewrites the data up to 3 times, because a Basilisk V3 sometimes
acknowledged a write and left the flash blank.

`transact` in this repo's `src/proto.rs` polls about 20 × 3 ms and resends the request if
the device stays busy. That is probably too short for flash writes and needs a slow variant.

### Header (250 bytes)

| Offset | Size | Content |
|---|---|---|
| 0 | 16 | GUID (any unique bytes) |
| 16 | 4 | item count, **little-endian** |
| 20 | 100 | UTF-8 name, zero padded |
| 120 | 130 | zero; Synapse puts a timestamp at 136 and a hash at 152 (FN `FEATURES.md`) |

The item count is **disputed**: SB writes the number of steps, FN writes the data length in
bytes. Read a Synapse-made macro to settle it.

### Event bytes

| Bytes | Meaning |
|---|---|
| `01 usage` / `02 usage` | key down / up (HID usage, modifiers `E0`–`E7`) |
| `08 mask` | mouse buttons held: 1 left, 2 right, 4 middle, 8 back, 16 forward |
| `0A 01` / `0A FF` | wheel up / down |
| `11 b` / `12 bb` / `13 bbb` / `14 bbbb` | delay in ms, 1–4 bytes |
| `15 xx xx yy yy` | cursor: SB says absolute `u16`, FN says relative `i16` (disputed) |

SB releases a tapped key after 50 ms, because games miss a press of about 1 ms. Media and
power events are not decoded by either project.

## Binding an input to a macro

### Function codes

SB `buttons.rs`, FN `src/device.rs` (`ButtonFunction::macro_play`).

| Playback | fnType | fnLen | fnData |
|---|---|---|---|
| N times (once = 1) | `0x03` | 3 | `idHi idLo n` |
| While held | `0x04` | 2 | `idHi idLo` |
| Toggle | `0x05` | 2 | `idHi idLo` |
| Sequence (FN only) | `0x0F` | 2 | `idHi idLo` |

### Keyboard keys: two command forms

**`02:12` / `02:92`** (this repo, `src/device.rs`; neither SB nor FN uses it):

```
[profile, keyId, mode, press, release, fnType, fnLen, fnData…]     data size 0x50
```

Inferred macro binding, "play once", profile 1, key A, default actuation:

```
01 1F 00 FF FF 03 03 00 01 01
```

This is a **guess** that combines this repo's record layout with the mouse function codes.

**`02:0D` / `02:8D`** (SB `commands.rs` `KEY`, `buttons.rs`):

```
[slot, keyId, layer, fnType, fnLen, d0, d1, d2, d3, d4]            data size 0x50
```

Slot 0 is live and unsaved, 1–5 are stored. SB's key list command is `02:8F`
`[slot, layer, offset]`. Both reads answered on `0266`; no write to it has been reported.
SB would offer macros on this keyboard because it answers `06:8E` and key reads, but nobody
has reported trying.

Whether the two forms share one stored record on `0266` is **unknown**.

`kb_set_thresholds` in this repo copies the whole record, so changing actuation keeps an
existing macro binding. `KeyFn` shows types 3, 4, 5 and 15 as `Other` and cannot write them.

### Mouse buttons (for reference)

`02:0C` / `02:8C`: `[profile, button, hypershift, fnType, fnLen, d0…d4]`. SB sends data
size `0x50`, FN `0x0A`. This repo implements FN's form in `src/mouse_buttons.rs` (macros on
mouse buttons: `src/macros.rs`).

Read on a real Viper V3 Pro (dongle `00C1`, reads only): all 8 buttons answer on both layers,
an unknown button returns fail, and **the layer byte in the reply is always 1**, whichever
layer was asked for. So a reply doesn't prove which layer it is about; `set()` reads both
layers back after a write. No write has been tried on real hardware yet.

## Which devices have macro memory

| Device | Macro memory | Evidence |
|---|---|---|
| Huntsman V2 Analog `0266` | answers `06:8E` / `06:80` | SB issue #30 |
| Viper V3 Pro `00C1` / `00C0` | **none**: every class `0x06` command returns `0x05` (not supported) | FN `FEATURES.md`, `ROADMAP.md`, `src/device.rs` |
| Basilisk V3 | yes, ids 1–100, 92160 bytes | SB `macros.rs`, `sim.rs`, issue #30 |
| Basilisk V2 | yes | FN `README.md`, `FEATURES.md` |

For the Viper V3 Pro, FN plays macros in software: the button sends F13–F24 and a tray
keyboard hook plays the macro (`src/player.rs`).

## Next steps, safest first

All step 1–3 commands are reads.

1. Send `06:8E`, `06:80` to the keyboard.
2. With Synapse, bind one onboard macro to one key, quit Synapse, then read that key with
   `02:92` and `02:8D`. This settles the function bytes and which record holds them.
3. Read that macro with `06:8B`, `06:88`, `06:89` and the header with `06:8C` / `06:84`.
   This settles the header id, the item count and the event bytes.
4. Only then write: one short macro to a free id, one unimportant key, read back, delete.
5. Test playback with Synapse closed, including after replugging the keyboard.
