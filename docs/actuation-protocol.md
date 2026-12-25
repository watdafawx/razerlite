# Huntsman V2 Analog: actuation, release point and debounce

Device: Razer Huntsman V2 Analog, USB `1532:0266`.

These commands let software set each key's press and release point, stored on the keyboard.
Command ids and payloads were taken from Synapse 4's device code. The implementation they
are described from has unit tests for the encoding only; it holds no USB captures and no
physical travel measurements. See "Verified and unverified".

## Transport

HID **feature reports** on **interface 3** (usage page `0x0C`). Report id 0, 90 bytes of
payload, so 91-byte buffers with hidapi.

| Byte | Field |
|---|---|
| 0 | status (reply): 0 new, 1 busy, 2 ok, 3 fail, 4 timeout, 5 not supported |
| 1 | transaction id |
| 2–4 | zero |
| 5 | data size |
| 6 | command class |
| 7 | command id (bit 7 set = read) |
| 8–87 | arguments |
| 88 | XOR of bytes 2–87 |
| 89 | zero |

The implementation cycles the transaction id through 0–31. Secretarybird's device database
uses `0x1F` for this keyboard.

To read a reply: send, wait 3 ms, get the feature report, and repeat while the status is 0
or 1. Accept it only if transaction id, class and command id match the request. Another
program using the device (Synapse) shares the reply buffer, so resend on a mismatch.

## Key record

| | class | id | data size |
|---|---|---|---|
| Read | `0x02` | `0x92` | `0x50` |
| Write | `0x02` | `0x12` | `0x50` |

```
offset  field
0       profile   onboard profile id
1       keyId     Razer matrix key id
2       mode      0 normal, 1 Hypershift
3       press     actuation point
4       release   release point
5       fnType    what the key does
6       fnLen     number of fnData bytes
7..     fnData
```

A read sends `[profile, keyId, mode]`. The reply is the whole record; check that its first
three bytes echo the request. Its length is `7 + fnLen`.

**A write replaces the whole record**, function included. To change only actuation: read,
change bytes 3 and 4, write the record back.

Set both modes (0 and 1) if the point should not change while Hypershift is held.

### Travel byte

```
byte = round(mm / 3.6 * 255), clamped to 1..254
mm   = byte * 3.6 / 255
0xFF = firmware default
```

| mm | byte |
|---|---|
| 1.2 | `0x55` |
| 1.5 | `0x6A` |
| 1.6 | `0x71` |
| 2.0 | `0x8E` |
| 3.6 | `0xFE` (255 is reserved for "default") |

Both fields are absolute positions in the key's travel, not distances. The implementation
only writes a `release` smaller than `press`; the gap between them is the hysteresis.

The implementation limits the press point to 1.5–3.6 mm. For the release point its slider
goes down to 1.0 mm and its MCP tool down to 0.1 mm. Whether the firmware enforces any of
these limits is unknown.

### Example

Profile 1, W (`keyId` 18), normal layer, press 2.0 mm, release 1.5 mm, key still types `w`
(`fnType` 2, data `[modifiers, HID usage]`):

```
args:  01 12 00 8E 6A 02 02 00 1A
report bytes 1..7:  <txn> 00 00 00 50 02 12
```

### Other key ids

A=31, S=32, D=33, W=18. These are position ids, not HID usages.

### Function types (bytes 5 onward)

Only needed to build a record from scratch; for actuation, keep what was read.

| fnType | fnLen | fnData | Meaning |
|---|---|---|---|
| 0 | 0 | | disabled |
| 1 | 1 | button | mouse button |
| 2 | 2 | modifiers, usage | key |
| 9 | 1 | code | power key |
| 10 | 2 | usage u16 BE | media key |
| 11 | 1 | `01` | double click |
| 12 | 1 | `01` | Hypershift |
| 13 | 4 | modifiers, usage, interval ms u16 BE | turbo key |
| 21 | 1 | code | Windows shortcut |

## Debounce

One setting for the whole keyboard.

| | class | id | data size |
|---|---|---|---|
| Read | `0x02` | `0x82` | `0x04` |
| Write | `0x02` | `0x02` | `0x04` |

```
[pressDebounceMs, pressMask, releaseDebounceMs, releaseMask]
```

The meaning of the two mask bytes is unknown. Read first and write them back unchanged.

## Active profile

| | class | id | data size | reply |
|---|---|---|---|---|
| Active profile | `0x05` | `0x84` | `0x01` | `[profile]` |
| Profile list | `0x05` | `0x81` | `0x50` | `[count, id…]` |

## Not covered: Rapid Trigger and Snap Tap

On this model they run in Synapse's software, which reads the analog stream and injects
keys. The firmware rejects the rapid-trigger commands of newer analog keyboards.

## Verified and unverified

Checked against the implementation's source and encoding tests:

- report layout and checksum;
- command class, id and data size for each command above;
- record layout, the travel formula and the function type table.

Based on Synapse's code and the implementation's documentation, **not independently verified
here**:

- that the travel byte is linear in physical millimetres (no measurement);
- the behaviour of values below 1.5 mm, or of `release >= press`;
- the meaning of the debounce mask bytes and the largest accepted debounce (the UI offers
  0–20 ms);
- which firmware versions accept these writes, and whether other analog models do;
- which function types each firmware accepts;
- the rapid-trigger rejection (no captured reply is on record).

## Implementation reference

`src/device.rs`: `mm_to_byte`, `kb_get_key`, `kb_set_thresholds`, `kb_get_debounce`,
`kb_set_debounce`, `kb_profiles`. `src/proto.rs`: `build`, `transact`.

---

## Draft issue text (not posted)

**Title:** Huntsman V2 Analog (0266): per-key actuation, release point and debounce commands

**Body:**

This follows the actuation requests in #30 and #86. These are the commands for the Huntsman
V2 Analog. They come from reading Synapse 4's device code; I have no USB captures to attach.

- Key record: read `02:92`, write `02:12`, size `0x50`:
  `[profile, keyId, mode, press, release, fnType, fnLen, fnData…]`
- Travel byte: `round(mm / 3.6 * 255)`, `0xFF` = default. Release is an absolute point below
  press.
- Writing replaces the whole record, so read, change bytes 3–4, write back.
- Debounce: read `02:82`, write `02:02`: `[pressMs, pressMask, releaseMs, releaseMask]`.

The attached write-up has the full layout and lists what is unverified (linearity of the
travel byte, the mask bytes, limits). This is for `0266` only; I don't know whether it
applies to the V3 Pro models.

Would you want this in Secretarybird? A read-only `02:92` probe in `secbird report` would be
a safe first step for collecting data from other owners.
