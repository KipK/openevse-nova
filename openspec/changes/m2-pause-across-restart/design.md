# Design: m2-pause-across-restart

## Context

A fresh Nova has no known previous state, so a controller that it finds asleep is an external stop, which only a user ends (owner decision Q1). `m2-ota-not-while-charging` D5 added one exception: a three-word note in RTC slow memory, written at the last check of an update's restart. Load shedding makes gate pauses frequent, so every other restart during one (installer restart, panic, watchdog) now strands the charge (`m2-load-shedding` R10, seen at L3).

This change makes the note follow the pause instead of the update. It also closes a small gap in the minimum off time (D7). Crates: `evse-core` (when a pause may be handed over, the off time), `api` (the note's words and the number they name), `firmware/esp32` (the memory, the writer, the reset cause).

## Assumptions

Levels: L1 source or host, L2 esp-emu, L3 hardware. "Unverified" rows that a decision rests on have a probe in tasks group 0.

| # | Fact the design relies on | Evidence |
|---|---|---|
| A1 | A first 0xFE reading of a new `Charger` latches an external stop. With a start hint it becomes Nova's gate pause instead, if it is received with the link up, within 15,000 ms of the creation, and with no controller reboot seen before it. The hint is used by the first observation only | `crates/evse-core/src/charger/run_state.rs:198`, `:300`; `charger/mod.rs:822-895`, `:260`; `types.rs:30` |
| A2 | Off, a user pause and an external stop come before "gate" in `paused_by`, in every combination: external first, then Off, user pause, gate. The status reads "gate" while a gate is closed and during the dwell after it | `charger/mod.rs:1255-1296` |
| A3 | `pause_confirmed_at_ms` is set only by a reading of 0xFE received after the controller accepted Nova's latest run command, a `$FS`. Any new run command or answer clears it | `charger/mod.rs:845-880` |
| A4 | The control loop changes the charger only through input calls (bytes, tick, command, installer settings, console), and `Turn::transmit` follows each of them with no `.await` in between. `poll_transmit` observes and updates once more, then hands out one frame, which is written after it returns | `firmware/esp32/src/control.rs:121-137`, `:227-300`, `:206-224`; `charger/mod.rs:617-660` |
| A5 | A command is one slot of `Slots`: `submit` opens it on core 0, `run` applies it on core 1 inside the same critical section, and it is not free or done before that. There are two submit sites: `command_path.rs` and, for the factory reset's Off, `reset_path.rs`. Both then call `CMD.try_send` | `crates/api/src/queue.rs` `submit`, `submit_exclusive`, `run`; `firmware/esp32/src/command_path.rs:52-61`; `reset_path.rs:157-178` |
| A6 | A handler can answer a command that core 1 has applied before the snapshot with it is published | `command_path.rs:73-78`; `queue.rs` `runs_published` |
| A7 | `[AtomicU32; 3]` in `#[ram(unstable(rtc_slow, persistent))]`, alone at `0x5000_0000`, checked by `build.sh`. esp-hal zeroes it only when the reset cause is power-on or unknown | esp-hal 1.3.0 `src/soc/mod.rs:228-233`; `firmware/esp32/build.sh:119-143`; `m2-ota-not-while-charging` A17, A18 |
| A8 | The words survive `software_reset()`: L3 on the 4 MB v1.0 board and on the test charger (classic ESP32, upstream bootloaders), L2 on ESP32-S3. After an owner power cycle they read zero (L3) | `m2-ota-not-while-charging` A18 (probe 0.1b), task 9.1 |
| A9 | A panic ends in the same `software_reset()`, cause 3 on both chips | `firmware/esp32/src/main.rs:96-101`; `watchdog.rs:38-48` |
| A10 | A hung core ends in the TIMG0 watchdog's system reset, cause 7: 5 s after core 0 hangs, at most 15 s after the control loop hangs. esp-hal disables the RTC watchdogs at start | `watchdog.rs:1-20`, `:65-68`; esp-hal `src/lib.rs:843-848`; L2 `test_hooks.py:427-482` |
| A11 | The words survive the watchdog's reset (cause 7). esp-hal's own names call it a reset of the digital core, and keep "digital core and rtc module" for causes 0x10, 0x12 and 0x13 | esp-hal `src/rtc_cntl/rtc/esp32.rs:16-52`, `esp32s3.rs:28-75`. **Unverified on hardware: probe 0.2** |
| A12 | Core 1 can load and store RTC slow memory on both chips. ESP-IDF's guide limits RTC **fast** memory to the PRO CPU on the classic chip and says nothing of the kind for slow memory. Probe 0.1b ran on core 0 only | ESP-IDF "Memory Types" (stable, esp32). **Unverified: probes 0.1, 0.2** |
| A13 | A load or store there costs a few µs at most (the memory runs on a slow bus) | **Unverified: probe 0.2**, bound in D3 |
| A14 | `own_seq` is the sequence of the `otadata` entry the image booted from. It is `None` with a blank `otadata` (USB flash), when no entry selects the running slot, and when `otadata` cannot be read. `Standing::no_entry` tells the first case from the others | `firmware/esp32/src/validity.rs:538-600`; `crates/nvs-map/src/otadata.rs:311-371`, `:408-425` |
| A15 | A switch writes a sequence above every entry with a good CRC, never 0 and never `0xFFFFFFFF`. The image's mark never changes a sequence | `otadata.rs:523-553`; `validity.rs:563-600` |
| A16 | `begin_switch` marks the slots `switched` before the first `otadata` erase. The sequence is 0 for a switch without a hold | `firmware/esp32/src/ota.rs:748-760`; `queue.rs` `enter_switched` |
| A17 | A new image invalidates its own entry at boot until it marks itself, so a crash before the mark boots the previous image, by another entry | `validity.rs:526-600`; `m1-ota` D7 |
| A18 | With a gate closed at boot, the link sends `$FS` even to a sleeping controller, since no run command was answered in this generation. With every gate open and the pause in its dwell it sends none | `crates/rapi/src/link/reconcile.rs:158-171`, `:205-207` |
| A19 | After a restart every shedding input is waiting: the cap is 0 with fallback `stop`, 6 A with fallback `min`, and a first live reading can still lower it. Two live readings of each needed input end the fallback | `openspec/specs/load-shedding/spec.md:196-230`; L3 `m2-load-shedding` 9.4, 9.5 |
| A20 | While Nova owns the button (`$FF B 0`, in the controller's EEPROM), a press only sends `$AN`: it neither wakes the controller nor puts it to sleep. During a gate pause a short press asks for a resume and a long one is only reported, so no press asks for a stop | `../open_evse/firmware/open_evse/main.cpp:2174-2189`; `charger/mod.rs:1111-1136` |
| A21 | The controller's sleep is RAM state. A controller that reboots comes back awake (0x00 or A), unless its delay timer is on: then it sleeps at boot, and wakes again within about 1 s inside the timer's window. Outside the window it goes back to sleep within about 1 s of any wake that no one made at its button | `J1772EvseController.cpp:1384-1388`; `main.cpp:2330-2372` |
| A22 | From a Nova boot to the first `$GS` reading: 94 ms on the test charger (L3), 33 ms in esp-emu (L2) | `m2-ota-not-while-charging` 9.1, 6.6 |
| A23 | Installer and shedding settings are stored before they are applied and answered. User limits and the mode are applied first and stored right after | `m2-load-shedding` D8; `openspec/specs/config/spec.md` |
| A24 | Budgets: `release esp32` 1,242,912 B (gate 1,372,864 B); classic main-stack margin 1,056 B (floor 1,000 B) | `m2-load-shedding` D12 |
| A25 | `Enable()` passes 0x00 for 250 ms before the relay closes with a vehicle. The status poll is 5,000 ms | `run_state.rs:153-156`; `crates/rapi/src/link/config.rs:25` |
| A26 | After `$FE` is answered, a 0x00 reading clears `wake_unconfirmed`, and `pause_sent` with a last state of 0x00 then does not start the off time | `run_state.rs:215-222`, `:377-381` |

## Goals / Non-Goals

**Goals:** the owner's case (a crash or restart at night during a shedding stop resumes by itself); no way for a restart to end a stop that is not Nova's; no flash write; almost no static memory.

**Non-Goals:** keeping a user pause across a restart, brownouts and power cuts, a rolled-back update, keeping shedding data, bounding crash loops beyond the existing 30 s rules.

## Decisions

### D1. Scope: a note kept up to date (option b)

| Option | Covers | Cost | Risk |
|---|---|---|---|
| a. Also write at the last check of an ordinary restart | Installer and unattended restarts | Smallest | Does not cover a crash, which is the owner's case |
| **b. Core 1 keeps the note up to date during the pause (chosen)** | a, plus panics and watchdog resets | One predicate, one call in the control loop, three clears on core 0; the restart's own write goes away | The note can lag behind the truth: closed by D2 to D5 |
| c. Record the pause in flash | b, plus power cuts | A flash write per pause and per resume | A power cut also reboots the controller, which wakes: nothing gained |

b is safe enough to prefer over a. The controller side of a lag is judged by the first reading, whatever the note says. The Nova side has no lag at all: the note is cleared in the same step as the change (D3), and before a command even reaches the control core (D4). What remains is R1. It exists in option a too.

**The principle.** The note never says "resume". It says "this sleep is Nova's gate pause". The new boot then applies the ordinary rules: every gate open for the dwell, 30 s of off time, no user pause, mode Normal. So Nova ends after the restart only what it would have ended without it.

### D2. When a pause may be handed over

New method `Charger::own_pause_to_hand_over(&self) -> bool`, the rules 3 to 6 of the old `handover_verdict` moved to the charger, plus the latch itself. All must hold at the last input's time:
1. link up, and status `Paused { by: Nova(Gate) }`: excludes an external stop, Off, a user pause, a pending resume, a `$FE` in flight, a stale reading and a fault (A2);
2. `run.nova_paused` and no `external_stop`: the exact latches that the takeover sets again;
3. `button_owned` (A20);
4. `pause_confirmed_at_ms.is_some()` (A3).

The short states "minimum off time" and "resuming" (milliseconds before the `$FE` in practice) are not covered: external stop, the safe side.

**A taken-over pause is not confirmed until this boot's own `$FS` is accepted and read back** (rule 4). With a gate closed at boot, the case of load shedding, that takes at most about one status poll (A18, A25). With every gate already open, no `$FS` goes out, and a second crash within the 30 s dwell gives an external stop. This is intended: a crash loop faster than one confirmation ends in an external stop.

### D3. One writer, in the control loop

`Turn::transmit` calls `self.keep_note()` after every `poll_transmit`, the last one included, and before the frame it returned is written:

```text
loop { let frame = charger.poll_transmit(now); keep_note(); let Some(frame) = frame else break; ... write ... }
```

`keep_note` computes `charger.own_pause_to_hand_over()`, then, inside one `Slots` critical section, reads the view `{ entry, no_slot_open }` and compares the RTC words with what they should be. It writes only on a difference and logs a change (`control: hand-over note set (entry N)` or `clear`). By A4 it runs after every change of the charger and before anything leaves the core: a frame, a published snapshot, the wake of a waiting handler.

- **Order of the stores.** To clear: the magic word first; one store is enough to void the note. To set: check word, number, magic last. A reset between two stores leaves no valid note, or the old one with every word intact.
- **Cost.** Usually one or two loads per call. Bound: 20 µs worst per call, measured in the test image (`WORST_NOTE_US`), against a control turn that already writes UART frames of 3.5 ms. If probe 0.2 is above it, keep a copy of the state in the `Turn` and touch RTC memory only on a change or after a clear by core 0.
- **Plain loads and stores only**, never a read-modify-write (existing rule of `handover_note.rs`).
- No flash access and no lock other than the critical section that the loop already takes several times per turn.
- **The restart writes nothing any more.** `decide_note`, its two calls and `handover_verdict` go away. The control loop is at least as fresh as the snapshot they used. Keeping a second setter on core 0 would be a hazard: it decides on a snapshot up to 1,000 ms old and could set the note again right after core 1 cleared it. Rule: **core 1 sets and clears, core 0 only clears.**

### D4. A command on its way clears the note

Both submit sites (A5) call `handover_note::clear()` after `submit` has opened the slot and before `CMD.try_send`. Core 1 sets the note only with no slot open, read in the critical section of its write. So, whatever the order:
- core 1 wrote before the slot opened: core 0's clear comes after it;
- core 1 looks after the slot opened: it sees the slot and clears.

From before the command is queued until the charger holds it, there is no note. This covers an answer sent before the snapshot is published (A6), a command sent to a hung control core, and a planned restart that gives up on one. A command that does not end the pause (a limit) costs a few milliseconds without a note.

A crash before the clear means that the command was never queued and never answered: the client sees a broken connection, as with a power cut.

### D5. What the note names

The words stay `[NOTE_MAGIC, n, !(NOTE_MAGIC ^ n)]`. Only the meaning of `n` widens: the `otadata` entry that **the next boot will come from**.

| State | `n` |
|---|---|
| Normal run, booted from an entry | its sequence (A14) |
| Booted with a blank `otadata` (`Standing::no_entry`) | `0xFFFFFFFF`, never a sequence (A15) |
| After a held update's switch | the new entry's sequence, as today |
| After a switch without a hold; no own entry; `otadata` unreadable | none, so no note |

`Slots` gains one `u32`, set at boot before core 1 starts, and its view returns this number. `begin_switch` calls `clear()` right after `Upload::switch` succeeds and before the first `otadata` erase (A16). From then on core 1 only writes the new number.

Why keep the binding (I13 of `m2-ota-not-while-charging`):
- **Crash without a switch:** same entry, accepted.
- **Rollback:** the previous image boots from another entry: not accepted. Without the clear at the switch, a note naming the old entry could wait through the new image's whole life, a user pause included, and be accepted after its rollback.
- **Downgrade to an image that ignores the note:** the note names that image's entry and stays in memory. A later switch writes a higher sequence: not accepted.
- **Downgrade to an image with the old note code:** it accepts a note only for its own entry, clears it at boot and writes only at a switch: same meaning.
- **Garbage:** magic and check word (2 × 32 bits), and D6.

`0xFFFFFFFF` is included because it costs one `match` arm, serves units installed over USB, and lets the L2 suite test crashes without an update first. Rejected: a fourth word with the time (RTC clock) to age the note. The first reading already judges the controller, and the binding judges the image.

### D6. Which resets keep a note

`boot_hint` accepts the words only if the reset cause is 3 (software: restart or panic) or 7 (Nova's TIMG0 watchdog), and clears them in every case, as today. `esp_hal::system::reset_reason()` is already read at boot.

| Reset | Cause | Memory | Result |
|---|---|---|---|
| Restart, panic | 3 | kept (A8, L3) | note accepted |
| Core 0 or control loop hung | 7 | kept (A11, probe 0.2) | note accepted |
| Brownout | 15 | may be kept or damaged | refused: the dip can have rebooted the controller into its delay timer's sleep |
| Bootloader's RTC watchdog, others | 9, 16, ... | unknown | refused |
| Power-on, reset button (EN) | 1 | zeroed by esp-hal | none |

A brownout is the one reset that a controller reboot can share a cause with, which is why the cause is checked and not only the words.

The log line becomes `boot: hand-over note <valid|none|stale|cause>`.

### D7. The off time after a wake whose closure was not seen

`wake_unconfirmed` stops at the first reading after the answer, 0x00 included (A26). Between that 0x00 and the next poll, up to 5 s later, the relay may close with its `$AT 03` lost. A `$FS` in that time does not start the off time: 25.0 to 29.75 s of open relay instead of 30 s (L1).

Fix, as sketched in `m2-load-shedding` and checked against the code: a second flag `closure_unseen` in `RunLatches`.
- Set in `wake_sent` (Nova's `$FE` or `$SB`, a console `$FE`).
- Cleared by `controller_rebooted`, and by a reading other than 0x00 with no `$FE` pending.
- Read by `pause_sent` and by a change into 0xFE in `on_state` (before it is cleared), next to `wake_unconfirmed`.

It is **not** read by the 0x00 branch of `on_state`. That is why `wake_unconfirmed` cannot simply live longer: that branch starts the off time at each 0x00 reading, so a controller that stays boot-locked after a `$SB` would be held for ever. A reboot from 0x00 already starts the off time.

One byte in a static `Charger`. Residual: the flag is lost at a Nova restart. If Nova crashes in the 250 ms after its `$FE` and the closure's report is lost again, the off time can still be up to 5 s short, once. Accepted.

### D8. After the restart

- **Off time and dwell.** The off time starts at Nova's start and the dwell once every gate is open, as today. So no `$FE` within 30 s of any boot, and crash loops cannot cycle the relay faster than that.
- **Load shedding, fallback `stop`:** the gate stays closed until two live readings of each input, then the dwell.
- **Load shedding, fallback `min`:** the cap is 6 A until readings come, even if the last cap before the crash was 0. If no reading arrives within 30 s of the boot, the charge resumes at 6 A until the first one, which lowers the cap at once if the house uses too much. The installer accepted 6 A without readings by choosing `min` (Q1).

### D9. Code placement and budgets

- `evse-core`: `own_pause_to_hand_over`, `closure_unseen`; `StartHint::UpdateHandover` is renamed `OwnPause`.
- `api`: `handover.rs` keeps the words and `note_read`, loses `handover_verdict` and `NoNote`, gains the pure decision "words to keep" from the offer and the view; `queue.rs` gains the boot entry and the view.
- `firmware/esp32`: `handover_note.rs` (`keep`, `clear`, `boot_hint` with the cause), one line each in `command_path.rs`, `reset_path.rs`, `ota.rs`; `restart.rs` loses its part; `validity.rs` returns the number for a blank `otadata`.

| Item | Bound |
|---|---|
| `release esp32` flash | + 1,000 B at most (code also leaves `restart.rs`) |
| Statics, `release esp32` | + 8 B at most; main-stack margin stays ≥ 1,000 B (1,056 B now) |
| RTC slow memory | 12 B, unchanged; `build.sh` check unchanged |
| Control loop | 20 µs worst per call |
| Flash writes | 0 |

Later work is not blocked: TLS, OCPP and TFT do not use this memory. An OCPP remote stop will have to be a pause of its own, not a gate, if it must survive a restart as a stop.

## Failure modes

Steps: N1 core 1 sets the note; N2 core 1 clears it; N3 core 0 clears it before a command; N4 core 0 clears it at a switch; N5 the reset; N6 the boot reads and clears; N7 the first reading decides; N8 Nova's `$FE`.

| Step | Error | Power cut, reset in the middle | Restart request | Concurrent request | Client gone, cancelled | Stale or reordered input |
|---|---|---|---|---|---|---|
| N1 | Cannot fail (RAM) | Words incomplete: no note. Same entry written again: every word intact | Restart waits as today; the note is already there | A slot open or a switch in the same critical section: not set (D4, D5) | A freed slot counts as closed: the command will never be applied | Rule 4 needs a reading received after the accepted `$FS`; a stale reading (15 s) or a link down reads "unknown": cleared |
| N2 | Cannot fail | Magic first: one store voids it. A reset before that store: the input was not acted on, no frame or answer left | As N1 | The command's own slot already cleared it (N3) | n/a | A late `$AT FE` latches the external stop, then N2, in one step |
| N3 | Queue full: the note is cleared for nothing, core 1 sets it again at its next call | Reset before the clear: the command was never queued. After it: no note | Planned restart with the command queued: no note | Two commands: each clears; core 1 waits until no slot is open | Handler dropped: slot freed, core 1 sets the note again | Core 1 hung: the clear stands until the watchdog's reset |
| N4 | Switch fails and is restored: the number is the own entry's again, core 1 rewrites | Reset before the first erase: no note, external stop. Between: a note for the new entry is not accepted by the old image | Restart after the switch: the note names the new entry | Factory reset is refused after the switch (existing) | The config task owns it | A second switch names a higher sequence |
| N5 | Core 1 hung for up to 15 s: the note is that old. Commands cleared it (N3); controller changes are judged by N7 | Power-on: zeroed. Brownout: refused (D6) | Installer restart and unattended restart: same path | n/a | n/a | A second reset before N6: the note is still there, same entry, no frame sent in between |
| N6 | Unreadable `otadata`: no number, not accepted | Reset during the clear: magic is cleared first. Reset after it: no note, external stop | Restart within seconds of a boot: no note yet (D2), external stop | Core 1 is not started yet | n/a | Words of an older switch: `stale`. Garbage: `none` |
| N7 | No reading within 15 s: hint dropped, external stop | As N6 | As N6 | A pause or Off accepted before the first reading stays in force over the takeover | Same | Controller awake, rebooted (seen), or a sleep reported with the link down: hint dropped. Not seen: R1 |
| N8 | `$FE` refused or lost: existing rules, one `$FE` per decision, else external stop | The note was cleared before the frame was written. The first reading decides | Same | A pause or a closing gate cancels it (existing) | n/a | Existing rules |

**Cases asked for:**

| Case | What happens | Why safe |
|---|---|---|
| User pause, then crash | No note, external stop | D2 rule 1, D4 |
| Off accepted, crash before it is stored | Boots in Normal, no note, external stop | D4 |
| Off then Normal during a stop, crash before Normal is stored | Boots in Off, no `$FE` | Mode gate |
| Installer or user lowers a limit, crash | Installer limits are stored before the answer. A user limit not stored yet is lost, as at a power cut: the charge may resume at the stored one | A23; not a stop |
| External stop before or during the pause | Status "external", no note | D2 rules 1 and 2, `m2-cancelled-wake-keeps-external-stop` |
| Button press not yet read | No press asks for a stop while the controller sleeps; the button must be owned | A20 |
| Controller woken by someone between the crash and the first reading | First reading not 0xFE: hint dropped | A1 |
| Controller rebooted in between | It comes back awake: same as above. Under its delay timer: R1 | A21 |
| Fast crash loop | First boot consumes the note; without a confirmation, the second finds none | D2, D6 |
| Slow crash loop during a stop | Each boot takes over, confirms, sets a new note. No `$FE` within 30 s of a boot | D8 |
| Crash loop caused by charging | As today: shedding pauses and resumes at each boot, at most one closure per 30 s | Not made worse |

### Invariants

- **P1.** The note is set only in a critical section where the charger offers its pause (D2) and no command is queued. [L1 1.3, 2.1]
- **P2.** After an input that ends the offer, the note is clear before any frame, snapshot or answer leaves the control core, and before Nova's `$FE` is written. [L1 1.3, L2 5.2]
- **P3.** From before a command is queued until the charger holds it, the note is clear. [L1 2.1, L2 5.2]
- **P4.** Only the control core sets the note. [L1 3.2, code search in the review]
- **P5.** A note is accepted only by a boot from the entry it names, after a reset of cause 3 or 7. [L1 2.2, L2 5.3]
- **P6.** Over any sequence of inputs, crashes and restarts, no `$FE` and no `$SB` that ends a pause is sent during a user pause or Off, or against an external stop without a later resume decision. [L1 1.4]
- **P7.** No `$FE` within 30,000 ms of a Nova start. [L1 1.4, L2 5.1]
- **P8.** A note is used by one boot only. [L2 5.3]
- **P9.** Whatever reports are lost after a wake, the relay is open for at least 30,000 ms between Nova's pause and Nova's next wake, within one Nova run. [L1 4.1, 4.3]
- **P10.** A controller that stays in 0x00 after a `$SB` is not held for ever. [L1 4.2]

## Risks / Trade-offs

- **R1. A controller reboot under its own delay timer, unseen, in the crash window.** The controller would sleep by its timer and Nova would take that sleep for its own. It needs a delay timer that is on (Nova never sets it), a controller reboot that does not reset the ESP32's power, and a crash of Nova within the same seconds. The likely common cause, a supply dip, is refused (D6). If it happens, Nova's `$FE` comes 30 s later at the earliest, the timer puts the controller back to sleep within about 1 s, and Nova latches that as an external stop: one relay cycle. The same residual was accepted for updates. Accepted, for `safety-reviewer`.
- **R2. Fallback `min`** can resume at 6 A before the first reading (D8, Q1).
- **R3. A second crash soon after the first** (before the confirmation, or within the dwell with every gate open) still needs a user. Safe side.
- **R4. A new image that crashes and is rolled back** still needs a user. Safe side; the user has just started an update.
- **R5. The mark's rewrite of `otadata`** (one erase, then a write) cut by a panic leaves the sequence free to be written again by a later switch. A wrong acceptance needs, on top, an older image that never clears the note and no power cycle. Same residual as "Erased `otadata`" in `m2-ota-not-while-charging` D5. Accepted.
- **R6. The watchdog keeps RTC memory** is unverified on hardware (A11). If probe 0.2 fails, cause 7 leaves the accepted list and a hung core needs a user. Panics and restarts do not depend on it.

## Migration Plan

None: no stored data. An update from today's release writes the note as before and this image reads it. Rollback: D5.

## Open questions for the owner

- **Q1. Fallback "Charge at 6 A" and a restart.** Today the guide says that charging stays paused if the last values left no room for the car. After a restart Nova has forgotten those values, so with "Charge at 6 A" the car may charge at 6 A until the first meter value, usually for a few seconds (30 s between two values, and the resume waits 30 s). With "Pause charging", the default, nothing changes. *Recommendation:* accept it and say so in the guide. The alternative is to wait for a first value after each restart, which would leave the car uncharged if the meter is also down. **Owner (2026-12-22): accepted, with the sentence in the guide.**

## Reviews

Filled in by tasks 0.3 and 0.4.
