---
name: rapi-protocol
description: OpenEVSE RAPI serial protocol facts and rules for openevse-nova (framing, checksum, seq ids, async $AT/$AB, command catalogue, forbidden commands, heartbeat comms-loss policy, v8 vs v9 controller differences). Use whenever reading, writing, testing or reviewing code that speaks RAPI.
paths:
  - "**/crates/rapi/**"
  - "**/crates/evse-core/**"
  - "**/firmware/**"
  - "**/tools/nova-rapi-relay/**"
---
# RAPI essentials (controller v8.2 / v9.0)

Full evidence is in `.local/docs/audit-m0-existing-firmware.md` §3. Source of truth is `../open_evse/firmware/open_evse/rapi_proc.cpp`.

## Framing
- 115200 8N1.
- TX: `$CC p1 p2 :SS^XK\r`. XK is the XOR of every byte before `^`, in 2 uppercase hex digits. SS is a 2-hex sequence id and must be the last token. Always send both.
- RX: `$OK [data] :SS^XK\r` or `$NK [data] :SS^XK\r`. Lines end with **CR only**. Ignore stray `\n`.
- A bad checksum is answered with `$NK` *without* SS: treat it as a NAK of the in-flight command.
- AVR buffer: lines over 31 chars are **silently dropped (no reply)**. With SS and checksum the body is ≤ 23 chars, and at most 10 tokens.
- Discard anything before `$`. At boot the controller prints a bare `0\r\n` or `1\r\n`, and `$Z0` debug lines exist.
- Hex fields: state, pilot and vflags (`$GS`, `$AT`), `$GE` flags, `$GF` counters. Everything else is decimal.

## Flow
- One command in flight. Timeout about 2 s with retry: the controller can block 1–5 s (GFI self-test before each relay close, over-temperature, ZC wait).
- `$AT st pilot amps vflags` can arrive **before** the reply to the current command, and follows every processed command. Route lines by prefix.
- `$AT` is not sent for every change (e.g. relay state): poll `$GS` anyway.
- `$AB postcode ver` means the controller rebooted. All volatile state is lost. Handling (change `m1-rapi-link-and-constraints` D8): re-send the target in force, within the permitted current, 6 A at least (`$SC n V` or `$FS`) at once, then resync `$GV $GY`, `$SY <i> 6` **only if `$GY` differs** (`$SY i a` resets the heartbeat timer like a pulse), `$SV 230000`, `$GE $GC $GS`, then the post-sync target, and `$SB` **last**: the boot lock keeps current off until Nova's limits are in place. With the boot lock disabled (`$GE` 0x2000, v9) a lost `$AB` is not flagged by vflag 0x4000: detect it by `$GG` voltage ≠ `$SV`, `$GS` elapsed reset, or capacity > target. Postcodes 07/08/09 (11 on SAMD) mean POST failed and the controller is stuck until a power cycle.
- `$FR` never replies: wait for `$AB`.

## Current control
- Dynamic current: `$SC n V` (volatile). It is capped by the persisted max **and** by the PP cable rating when PP auto-ampacity is on (EmonEVSE).
- `$NK n` means the value was clamped to `n`, and it was still applied.
- Persisted `$SC n` writes EEPROM on every call: use it only on explicit installer change.
- Minimum is 6 A, 1 A steps, uint8.
- Pause: `$FS` (sleep, +12 V, graceful). Resume: `$FE`. `$FD` (disable, −12 V, all checks off) is for exceptional cases only.
- Faults cannot be cleared by RAPI (only unplug, `$FR` or a power cycle). Never try.

## Forbidden in normal code paths
`$SC n M` (write-once hardware max), `$FF D|F|G|R|T|V|O|Z 0` (persistently disables safety checks), `$FF P 0` (removes PP cable cap), `$FF L 0` (removes boot lock), `$Z0`, `$FF E x` (echo bug), `$SK` without argument, `$FC` (also zeroes total Wh). Installer tools only, behind installer auth, with explicit confirmation. Every `$FF` writes EEPROM on each call: read `$GE` first, send only on a real change. LCD text must not contain `$ ^ *` (`*` starts an additive checksum); a colon is refused on the console only.

## Comms-loss safety (no controller firmware change)
- Heartbeat: `$SY <interval_s> <fallback_a>` is persisted in controller EEPROM. Pulse with `$SY` every interval/3.
  - On a missed pulse the controller drops to the fallback current, **≥ 6 A, and never stops**. Keep interval ≤ 60 s (AVR overflow bug).
  - A `$NK` pulse reply means a pulse was missed. Clear it by re-sending `$SY <i> 6` (resets the flag and timer, writes EEPROM only on change), then resend `$SC n V`. Never use `$SY 165` in normal paths: the ack raises the current to the EEPROM max until `$SC` arrives (change `m1-rapi-link-and-constraints` D7; source-level, L3 pending).
  - Pulse only while the link is confirmed up and the core target is fresh; otherwise let the controller fall back.
- The controller lowers current only if the fallback is below the present current; that is why the fallback is always 6.
- Project decision: on comms loss the charge is limited to **6 A** by the heartbeat (`$SY <interval> 6`, set at startup and after `$AB`). No `$S3` time-limit dead-man (`$S3`/`$SH` only exist in `noWiFi` builds anyway).
- Boot lock: after a controller reboot the EVSE stays idle until `$SB`.

## Variant differences
- Detect the variant by `$GV` suffix (`.T2` EmonEVSE v8.2, `.core`, `.legacy`, `.SAMD`, `.noWIFI`) and by `$NK` on unsupported commands (v8.2 lacks `$GZ $GO $GR $SR $FC $FF P/L/O`).
- v8.2 also PP-clamps a persisted `$SC n` (and writes the clamped value); v9 clamps only `$SC n V`. `$GE` bit 0x0040 is AUTO_START_DISABLED on v8.2 but PP_AUTO_AMPACITY on v9.
- v9 prints a `0\r\n` junk line after `$AB`; v8.2 does not.
- Front button `$AN`: present on v8.2 (`BTN_MENU`). In 9.0.0 it is only in `noWiFi` builds.
- `$FF B` and the button code are compiled together (`BTN_MENU`, v8.2.3 and 9.0.0), so Nova takes `$FF B 0` refused twice with the sequence id as "no button", from generation 8 on (`m3-restart-without-button` D1, D2; a silent or bare `$NK` proves nothing). At each new controller generation, check in `rapi_proc.cpp` and `main.cpp` that both are still under the same switch: a build that refuses the letter but keeps the button would let Nova undo a press.
- v9 has PP auto-ampacity compiled in but off at runtime (`$FF P 1`), and no EU/EmonEVSE environment.

## Testing
OpenEVSE_Emulator diverges from the real controller:
- no seq-id echo, lenient checksums, accepts LF;
- `$GU`/`$GF`/`$GP` formats differ, vflags bits collide;
- no `$S3 $SH $SB $SV $SY`-ack semantics in places.

So golden frames from real controllers are the reference. Use the emulator for flow, not format.
