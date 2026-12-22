# Design: m2-pause-across-restart

## Context

A fresh Nova has no known previous state, so a controller that it finds asleep is an external stop, which only a user ends (owner decision Q1). `m2-ota-not-while-charging` D5 added one exception: a three-word note in RTC slow memory, written at the last check of an update's restart. Load shedding makes gate pauses frequent, so every other restart during one (installer restart, panic, watchdog) now strands the charge (`m2-load-shedding` R10, seen at L3).

This change makes the note follow the pause instead of the update. It also closes a small gap in the minimum off time (D7). Crates: `evse-core` (when a pause may be handed over, the off time), `api` (the note's words and the number they name), `firmware/esp32` (the memory, the writer, the reset cause).

## Assumptions

Levels: L1 source or host, L2 esp-emu, L3 hardware. "Unverified" rows that a decision rests on have a probe in tasks group 0.

| # | Fact the design relies on | Evidence |
|---|---|---|
| A1 | A first 0xFE reading of a new `Charger` latches an external stop. With a start hint it becomes Nova's gate pause instead, if it is received with the link up, within 15,000 ms of the creation, and with no controller reboot seen before it. The hint is used by the first observation only. Today it does **not** look at the boot lock: D2 adds that | `crates/evse-core/src/charger/run_state.rs:198`, `:300`; `charger/mod.rs:822-895`, `:260`; `types.rs:30` |
| A2 | Off, a user pause and an external stop come before "gate" in `paused_by`, in every combination: external first, then Off, user pause, gate. The status reads "gate" while a gate is closed and during the dwell after it | `charger/mod.rs:1255-1296` |
| A3 | `pause_confirmed_at_ms` is set only by a reading of 0xFE received after the controller accepted Nova's latest run command, a `$FS`. Any new run command or answer clears it | `charger/mod.rs:845-880` |
| A4 | The control loop changes the charger only through input calls, and `Turn::transmit` follows each of them: `handle_bytes`, `handle_tick`, `command` (through `Slots::run`), installer settings (`doorbell`), `set_wall_clock`, `console_submit`, `hold_for_update` and `hold_local_resume`. `observe_grid` and `set_shedding` act at the next input call. `request_energy_read`, `take_energy_read` and `request_status_*` change no latch. One exception to the order: `doorbell()` wakes the waiting handler **before** `transmit` (fixed by D3). `poll_transmit` observes and updates once more, then hands out one frame, which is written after it returns | `firmware/esp32/src/control.rs:121-137`, `:206-307`; `charger/mod.rs:617-660` |
| A5 | A command is one slot of `Slots`: `submit` opens it on core 0, `run` applies it in the control loop inside the same critical section, and it is not free or done before that. There are two submit sites: `command_path.rs` and, for the factory reset's Off, `reset_path.rs`. Both then call `CMD.try_send` | `crates/api/src/queue.rs` `submit`, `submit_exclusive`, `run`; `firmware/esp32/src/command_path.rs:52-61`; `reset_path.rs:157-178` |
| A6 | A handler can answer a command that the control loop has applied before the snapshot with it is published | `command_path.rs:73-78`; `queue.rs` `runs_published` |
| A7 | `[AtomicU32; 3]` in `#[ram(unstable(rtc_slow, persistent))]`, alone at `0x5000_0000`, checked by `build.sh`. esp-hal zeroes it only when the reset cause is power-on or unknown | esp-hal 1.3.0 `src/soc/mod.rs:228-233`; `firmware/esp32/build.sh:119-143`; `m2-ota-not-while-charging` A17, A18 |
| A8 | The words survive `software_reset()`: L3 on the 4 MB v1.0 board and on the test charger (classic ESP32, upstream bootloaders), L2 on ESP32-S3. After an owner power cycle they read zero (L3) | `m2-ota-not-while-charging` A18 (probe 0.1b), task 9.1 |
| A9 | A panic ends in the same `software_reset()`, cause 3 on both chips | `firmware/esp32/src/main.rs:96-101`; `watchdog.rs:38-48` |
| A10 | A hung core ends in the TIMG0 watchdog's system reset, cause 7: 5 s after core 0 hangs, at most 15 s after the control loop hangs. esp-hal disables the RTC watchdogs at start | `watchdog.rs:1-20`, `:65-68`; esp-hal `src/lib.rs:843-848`; L2 `test_hooks.py:427-482` |
| A11 | The words survive the watchdog's reset (cause 7). esp-hal's own names call it a reset of the digital core, and keep "digital core and rtc module" for causes 0x10, 0x12 and 0x13 | esp-hal `src/rtc_cntl/rtc/esp32.rs:16-52`, `esp32s3.rs:28-75`. Probe 0.1: intact after a hang of the control loop and of core 0, next boot reads cause 7 [L2]. Probe 0.2, classic v1.0 board: the same, and zero after a power cut (cause 1) [L3, 2026-12-22]. v3.0 chip: kept across a restart (task 8.1) [L3]; after a watchdog reset, open |
| A12 | Either CPU can load and store RTC slow memory on the classic chip (RTC **fast** memory is for the PRO CPU only). The S3 page gives the same bus access without naming a CPU | https://developer.espressif.com/blog/2024/08/esp32-memory-map-101/ ("can be accessed by either CPU"); probe 0.1: core 1 writes, core 0 reads, on the S3 [L2]. On hardware, v3.0 chip: core 1 writes, core 0 reads after a restart and an update (task 8.1) [L3, 2026-12-23] |
| A33 | The control loop runs on core 1, or on core 0 on classic chips below v3.0. The network side is always core 0. This design holds for both: it relies on the critical section and on the order of the steps, not on the core | `firmware/esp32/src/cores.rs:1-22` |
| A13 | A load or store there costs a few µs at most (the memory runs on a slow bus) | Probe 0.2, classic v1.0 board at 240 MHz, interrupts masked, worst of 1,000: one load 4.1 µs, one store 8.0 µs, three loads 6.2 µs, three stores 4.2 µs, the same with HTTP traffic [L3, 2026-12-22]. The critical section with three loads, interrupts not masked around it: median 6.3 µs, worst 80 µs with traffic, interrupt handlers included |
| A14 | `own_seq` is the sequence of the `otadata` entry the image booted from. With a blank `otadata` and no factory partition (both tables of Nova), the bootloader writes {sequence 1, valid} before it starts the app, so a unit flashed over USB boots with `own_seq` 1. `None`: `otadata` cannot be read, or no entry selects the running slot | `firmware/esp32/src/validity.rs:538-600`; `crates/nvs-map/src/otadata.rs:311-371`, `:408-425`; ESP-IDF `release/v4.4` and `release/v5.5` bootloader sources; probe 0.1 [L2]. The bootloaders of real units are not observed: if one leaves it blank, there is no note |
| A15 | A switch writes a sequence above every entry with a good CRC, never 0 and never `0xFFFFFFFF`. The image's mark never changes a sequence | `otadata.rs:523-553`; `validity.rs:563-600` |
| A16 | `begin_switch` marks the slots `switched` before the first `otadata` erase. The sequence is 0 for a switch without a hold | `firmware/esp32/src/ota.rs:748-760`; `queue.rs` `enter_switched` |
| A17 | A new image invalidates its own entry at boot until it marks itself, so a crash before the mark boots the previous image, by another entry | `validity.rs:526-600`; `m1-ota` D7 |
| A18 | With a gate closed at boot, the link sends `$FS` even to a sleeping controller, since no run command was answered in this generation. With every gate open and the pause in its dwell it sends none | `crates/rapi/src/link/reconcile.rs:158-171`, `:205-207` |
| A19 | After a restart every shedding input is waiting: the cap is 0 with fallback `stop`, 6 A with fallback `min`, and a first live reading can still lower it. Two live readings of each needed input end the fallback | `openspec/specs/load-shedding/spec.md:196-230`; L3 `m2-load-shedding` 9.4, 9.5 |
| A20 | While Nova owns the button (`$FF B 0`, in the controller's EEPROM), a press only sends `$AN`: it neither wakes the controller nor puts it to sleep. During a gate pause a short press asks for a resume and a long one is only reported, so no press asks for a stop | `../open_evse/firmware/open_evse/main.cpp:2174-2189`; `charger/mod.rs:1111-1136` |
| A21 | The controller's sleep is RAM state. A controller that reboots comes back awake (0x00 or A), unless its delay timer is **on**: then it sleeps at boot. The timer then acts only if it is also **valid**: it wakes the controller inside its window, and outside it puts it back to sleep within about 1 s of any wake that no one made at its button. A timer that is on but not valid (start equal to stop, which `$ST` accepts) sleeps the controller at boot and never again, so a `$FE` would let the charge go on | `J1772EvseController.cpp:1384-1388`; `main.cpp:2330-2372`; `open_evse.h:1274`; `rapi_proc.cpp:584-601` |
| A22 | From a Nova boot to the first `$GS` reading: 94 ms on the test charger (L3), 33 ms in esp-emu (L2) | `m2-ota-not-while-charging` 9.1, 6.6 |
| A23 | Installer and shedding settings are stored before they are applied and answered. User limits and the mode are applied first and stored right after | `m2-load-shedding` D8; `openspec/specs/config/spec.md` |
| A24 | Budgets: `release esp32` 1,242,912 B (gate 1,372,864 B); classic main-stack margin 1,056 B (floor 1,000 B) | `m2-load-shedding` D12 |
| A25 | `Enable()` passes 0x00 for 250 ms before the relay closes with a vehicle. The status poll is 5,000 ms | `run_state.rs:153-156`; `crates/rapi/src/link/config.rs:25` |
| A26 | After `$FE` is answered, a 0x00 reading clears `wake_unconfirmed`, and `pause_sent` with a last state of 0x00 then does not start the off time. Nor does a 0xFE reading when the reading before the `$FE` was 0xFE too: the window needs a change of state | `run_state.rs:215-222`, `:241-248`, `:377-381` |
| A27 | The controller sets its boot lock at **every** boot, before any sleep of its delay timer, and only `$SB` clears it. vflag 0x4000 shows it. PlatformIO builds have it (`-D BOOTLOCK`), although `open_evse.h:84` has it commented out; `$FF L 0` disables it. The test charger has it | `J1772EvseController.cpp:1308-1311`; `rapi_proc.cpp:490-502`; `platformio.ini:32` |
| A28 | `$GS` and `$AT` give the state and the vflags in the same line, and the charger observes one line at a time: the first state comes with its lock bit | `crates/rapi/src/link/replies.rs:82-84`, `:532-533` |
| A29 | Nova sends `$SB` only for a run target with no pause held. After a controller boot during which a gate stayed closed, the lock is shown until the first resume | `crates/rapi/src/link/mod.rs:862-888` |
| A30 | Neither Nova nor esp-hal 1.3.0 arms a brownout reset on these two chips. A supply dip gives a power-on reset (words zeroed), or a crash with cause 3 or 7, or nothing | esp-hal `src/rtc_cntl/mod.rs:131`; no brownout code in `firmware/esp32/src` |
| A31 | Between `esp_hal::init` and `storage::boot`, which gives `own_seq`, several steps can crash. A test image can panic there (`--fail-boot-early`) | `firmware/esp32/src/main.rs:151-214`; `fail_boot.rs` `before_self_mark` |
| A32 | A power limit received on its topic is not stored. After a restart Nova uses the configured limit until a message comes. A limit published retained comes back at the broker connection, even with "use retained values" off | `docs/mqtt-meter-recipe.md` section 5; `crates/evse-core/src/shedding/shedder.rs:465` |
| A34 | `Sleep()` sets 0xFE and sends the `$AT` with the relay flag 0x0040 still set. `Update()` then opens the relay and clears the flag when the vehicle stops drawing, or after 3,000 ms. The flag alone sends no `$AT`. Read in the source; no capture of it | controller `J1772EvseController.cpp:748-766`, `:1486-1512`, `:515`; `J1772EvseController.h:125`; `rapi_proc.cpp:169-176` |

## Goals / Non-Goals

**Goals:** the owner's case (a crash or restart at night during a shedding stop resumes by itself); no way for a restart to end a stop that is not Nova's; no flash write; almost no static memory.

**Non-Goals:** keeping a user pause across a restart, brownouts and power cuts, a rolled-back update, keeping shedding data, bounding crash loops beyond the existing 30 s rules.

## Decisions

### D1. Scope: a note kept up to date (option b)

| Option | Covers | Cost | Risk |
|---|---|---|---|
| a. Also write at the last check of an ordinary restart | Installer and unattended restarts | Smallest | Does not cover a crash, which is the owner's case |
| **b. The control loop keeps the note up to date during the pause (chosen)** | a, plus panics and watchdog resets | One predicate, one call in the control loop, three clears on the network side; the restart's own write goes away | The note can lag behind the truth: closed by D2 to D5 |
| c. Record the pause in flash | b, plus power cuts | A flash write per pause and per resume | A power cut also reboots the controller, which wakes: nothing gained |

b is safe enough to prefer over a. The controller side of a lag is judged by the first reading, whatever the note says. The Nova side has no lag at all: the note is cleared in the same step as the change (D3), and before a command even reaches the control loop (D4). What remains is R1. It exists in option a too.

**The principle.** The note never says "resume". It says "this sleep is Nova's gate pause". The new boot then applies the ordinary rules: every gate open for the dwell, 30 s of off time, no user pause, mode Normal. So Nova ends after the restart only what it would have ended without it.

### D2. When a pause may be handed over

New method `Charger::own_pause_to_hand_over(&self) -> bool`, the rules 3 to 6 of the old `handover_verdict` moved to the charger, plus the boot lock. All must hold at the last input's time:
1. link up, and status `Paused { by: Nova(Gate) }`: excludes an external stop, Off, a user pause, a pending resume, a `$FE` in flight, a stale reading and a fault (A2);
2. `button_owned` (A20);
3. `pause_confirmed_at_ms.is_some()` (A3);
4. the latest vflags are known and show the boot lock released (A27).

The latches that the takeover sets again (`nova_paused`, no `external_stop`) follow from rules 1 and 3 together, so they are a `debug_assert`, not a rule. Rule 1 alone does not give `nova_paused`: a closed gate reads "gate" without it. But a `$FS` accepted and then confirmed always leaves `nova_paused` or an external stop (`run_state.rs:241-259`, `:310-314`), rule 1 excludes the second, and whatever clears `nova_paused` also voids the confirmation (by reading the code).

**The takeover checks the lock too.** A first reading that shows the lock, or whose vflags are unknown, drops the hint: external stop. A released lock proves that the controller has not rebooted since a `$SB`; rule 4 proves that this `$SB` came before the note. So a controller that rebooted while Nova was down, delay timer included, is never taken for a sleep of Nova's. The limits of this proof are R1.

**What it costs.** After a power cut or a controller reboot, the lock stays until the first resume (A29). A Nova restart in that first pause, an update included, needs a **Resume**. Today an update there resumes by itself.

The short states "minimum off time" and "resuming" (milliseconds before the `$FE` in practice) are not covered: external stop, the safe side.

**A taken-over pause is not confirmed until this boot's own `$FS` is accepted and read back** (rule 3). With a gate closed at boot, the case of load shedding, that takes at most about one status poll (A18, A25). With every gate already open, no `$FS` goes out, and a second crash within the 30 s dwell gives an external stop. This is intended: a crash loop faster than one confirmation ends in an external stop.

### D3. One writer, in the control loop

`Turn::transmit` calls `self.keep_note()` after every `poll_transmit`, the last one included, and before the frame it returned is written:

```text
loop { let frame = charger.poll_transmit(now); keep_note(); let Some(frame) = frame else break; ... write ... }
```

`keep_note` computes `charger.own_pause_to_hand_over()`, then, inside one `Slots` critical section, reads the view (D5) and compares the RTC words with what they should be, and writes on a difference only. The log line of a change (`control: hand-over note set (entry N)` or `clear`) comes **after** the critical section, which the network side also waits for. By A4 it runs after every change of the charger and before anything leaves the core: a frame, a published snapshot, the wake of a handler that waits for a command. `doorbell()` also calls `transmit` first, then `SUBMIT_WAKE`, but that wakes only the `installer_submit` task. It does **not** hold back the answer to an installer PUT: its handler polls `poll_put` every 10 ms and can see `Applied` before `transmit`. This is harmless, because no PUT ends an offer.

- **Order of the stores.** To clear: the magic word first; one store is enough to void the note. To set: check word, number, magic last. A reset between two stores leaves no valid note, or the old one with every word intact.
- **Cost.** Usually one or two loads per call. Bound: 20 µs worst per call, against a control turn that already writes UART frames of 3.5 ms. Measured by probe 0.2 on core 0: 8.0 µs at worst for the accesses themselves (A13). D3 stands.
- **Plain loads and stores only**, never a read-modify-write (existing rule of `handover_note.rs`).
- No flash access and no lock other than the critical section that the loop already takes several times per turn.
- **The restart writes nothing any more.** `decide_note`, its two calls and `handover_verdict` go away. The control loop is at least as fresh as the snapshot they used. Keeping a second setter on the network side would be a hazard: it decides on a snapshot up to 1,000 ms old and could set the note again right after the control loop cleared it. Rule: **the control loop sets and clears, the network side only clears.**

### D4. A command on its way clears the note

**One function queues a command**: it calls `handover_note::clear()`, then `CMD.try_send`. Both submit sites (A5) call it after `submit` has opened the slot. The sending side of `CMD` is private to its module, so a later command path (OCPP, a schedule) cannot queue without the clear.

The control loop sets the note only with no slot open, read in the critical section of its write. So, whatever the order:
- the control loop wrote before the slot opened: the network side's clear comes after it;
- the control loop looks after the slot opened: it sees the slot and clears.

From before the command is queued until the charger holds it, there is no note. This covers an answer sent before the snapshot is published (A6), a command sent to a hung control loop, and a planned restart that gives up on one. A command that does not end the pause (a limit) costs a few milliseconds without a note.

A crash before the clear means that the command was never queued and never answered: the client sees a broken connection, as with a power cut.

**Rejected: the control loop as the only writer.** It is simpler, but a hung loop would keep its note: the user presses Off, gets a 504, the watchdog resets the unit, Off was never stored, and the new boot resumes the charge of a user who asked for Off.

### D5. What the note names

The words stay `[NOTE_MAGIC, n, !(NOTE_MAGIC ^ n)]`. Only the meaning of `n` widens. It names **the `otadata` entry that the bootloader will boot next if no image fails before that**: the running image's own entry or, after a held update's switch, the entry that the switch writes.

| State | `n` |
|---|---|
| Normal run, booted from an entry | its sequence (A14) |
| After a held update's switch | the new entry's sequence, as today |
| After a switch without a hold; `otadata` unreadable; no entry for the running slot | none, so no note |

The running image's own number is a static of `handover_note.rs`, set at boot before the control loop starts. `Slots` does not know it: its view gives `switched`, the sequence of the switch and "no slot open", and `keep` picks the number.

`begin_switch` calls `clear()` right after `Upload::switch` succeeds and before the first `otadata` erase (A16). From then on the control loop only writes the new number.

**Rejected: no clear at the switch**, on the ground that the control loop rewrites the note anyway. It does not after a switch without a hold, nor if it is hung or the unit resets first. A note that names the old entry could then wait through the whole life of an image that never clears it, a user pause included, and be accepted after its rollback.

Why keep the binding (I13 of `m2-ota-not-while-charging`):
- **Crash without a switch:** same entry, accepted.
- **Rollback:** the previous image boots from another entry: not accepted.
- **Downgrade to an image that ignores the note:** the note names that image's entry and stays in memory. A later switch writes a higher sequence: not accepted.
- **Downgrade to an image with the old note code:** it accepts a note only for its own entry, clears it at boot and writes only at a switch: same meaning.
- **Garbage:** magic and check word (2 × 32 bits), and D6.

Rejected: a number of its own for a blank `otadata`. The app never sees one (A14), and no note is the safe side. Rejected: a fourth word with the time (RTC clock) to age the note. The first reading already judges the controller, and the binding judges the image.

### D6. Reading the note at boot

**Read and clear first, judge later.** `handover_note::take()` runs right after `esp_hal::init`: it reads the words and the reset cause, clears the words (magic first) and returns both. They stay in RAM. `judge(taken, own)` runs once `storage::boot` has given `own_seq`, before the `Charger` exists. Today both happen at the second point, so a boot that crashes in between (A31) leaves the note for a later boot, by which time the controller may have been stopped by someone else.

`judge` accepts the words only if the reset cause is 3 (software: restart or panic) or 7 (Nova's TIMG0 watchdog). For any other cause it passes `None` as the own entry to `note_read`, which then never answers `valid`. This filter is a pure function in `api`, tested on the host.

| Reset | Cause | Memory | Result |
|---|---|---|---|
| Restart, panic | 3 | kept (A8, L3) | note accepted |
| Core 0 or control loop hung | 7 | kept (A11, probe 0.2) | note accepted |
| Bootloader's RTC watchdog, any other | 9, 15, 16, ... | unknown | `stale` or `none` |
| Power-on, reset button (EN) | 1 | zeroed by esp-hal | none |

**The cause is a filter, not a proof.** It keeps out resets that Nova does not make. It says nothing about the supply: no brownout reset is armed (A30), so a dip that also rebooted the controller can end in cause 3 or 7. The boot lock (D2) covers that case.

The log line stays `boot: hand-over note <valid|none|stale>`; the boot already logs the reset cause. Test images also write what `take` found (`boot: hand-over words <N|none>`; `none` for three zeros): an image that crashes before `judge` has no other trace. The line goes straight to the log UART, before the banner and with no time stamp: such an image never yields, so the logger's pipe is never drained. Release images have no such line.

A clear by the network side logs `network: hand-over note clear`, or the log would show two `set` in a row.

### D7. The off time after a wake whose closure was not seen

`wake_unconfirmed` stops at the first reading after the answer, 0x00 included (A26). When the `$AT 03` of the relay closure is lost, the relay can then open with no off time started. Measured before the fix (L1), from the opening to the next `$FE` or accepted Resume:

| Case | Off time |
|---|---|
| Nova's wake, 0x00 read, then a `$FS` before the next poll | 25.0 to 29.75 s |
| Nova's wake, 0xFE read before and after it (no change of state) | 1 s |
| Fault, then 0x00, then a `$FS` or the controller's own sleep: the controller ends a fault by itself and closes the relay with no command of Nova's (`J1772EvseController.cpp` l.1714) | 0 s |
| Local wake (button, delay timer), 0x00 read, then a `$FS` or the controller's own sleep | 0 s |
| Nothing read of the wake or of the closure: local wake between two 0xFE readings or from "disabled", vehicle plugged in with 0x01 as the last reading | 0 to 2 s |
| Fault never reported: 0x03, then 0x00, then a `$FS` | 27 s |

Fix: a second flag `closure_unseen` in `RunLatches`, the watch on a wake.
- **Set** when a `$FE`, Nova's or the console's, is taken; when Nova's `$SB` is taken, unless the last reading was 0xFE; by a fault reading; and by a 0x00 reading right after 0xFE. A reboot's `$AT 00` reads as the last one, until its notice clears the flag.
- **Used** by `pause_sent` and by a 0xFE reading, even with no change of state: both start the off time, the reading once per wake. Not by a 0xFE read again after a refused `$FE`, which closes no relay (an old refusal does not count against a later console `$FE`).
- **A `$SB` with 0xFE as the last reading** does not set it: it wakes no sleeping controller and comes right before the `$FE` that resumes a locked one, which it must not hold back. If a press had woken the controller unseen, `wake_unconfirmed` covers a `$FS` sent before the next reading, and a 0x00 reading starts the watch as a local wake.
- **Cleared** only by a reading of 0x01 to 0x03, by the 0xFE reading that used it, and by `controller_rebooted`. Not by 0x00, a fault or an unknown state, nor by a `$FS`: it can be lost, and the controller sleep by itself later.
- **A reading taken while a `$FE` is pending**, a console one included, neither uses nor clears it: it may be from before the wake.

The flag is **not** read by the 0x00 branch of `on_state`. That is why `wake_unconfirmed` cannot simply live longer: that branch starts the off time at each 0x00 reading, so a controller that stays in 0x00 after a `$SB` would be held for ever. After Nova's wake, a reboot from 0x00 already starts the off time.

Visible effects, all of them a longer wait, never a block: each off time needs a new `$FE`, a new pause or a new sleep of the controller. For up to 30 s, a Resume is refused as too soon:
- after a `$FE` answered `$OK` that woke nothing;
- when the controller goes to sleep right after a fault;
- when it is woken and put back to sleep locally before Nova reads it awake, also under its boot lock, where the relay never closed.

A charge that the controller restarts by itself after a fault is not delayed.

Second rule, for a wake or a closure of which Nova read nothing: **a 0xFE reading whose vflags show the relay closed (0x0040) starts the off time**, whatever was read before it. A controller put to sleep during a charge sends its `$AT fe` before it opens the relay, so the flag is still set there, and in the polls until the vehicle stops drawing, 3 s at most (A34). This rests on the controller source, not on a capture.

- **A flag that stays set holds nothing for ever.** The start moves only within 3,000 ms of the first such reading in a row. Another reading, a link cut or a controller reboot ends the row: after a cut, the first line read may end another charge (found by the review 7.2, 2 s of off time before). So a flag that stays set gets at most one more start per cut or reboot. After a new `$FE`, the first 0xFE reading starts the off time by the watch, once. The controller clears the flag itself when it opens the relay, so a welded relay does not keep it set.
- **Visible effect**: after a pause while the vehicle draws, a poll in those 3 s may move the start: a Resume is possible up to 3 s later than before.

A few bytes in a static `Charger`. What remains:
- **both reports lost**, of the closure and of the sleep (the `$AT fe`, and no poll while the relay is still closed): the off time can be missing. The same for a second closure and sleep, both between two polls, more than 3 s after a sleep that showed the flag: up to 5 s short;
- **a stop while Nova's `$FE` waits for a lost answer**, with the `$AT fe` lost too: 0 to 2 s of off time, once (R8, third case);
- a fault or a local wake, 0x00 read, an unseen closure, then a controller **reboot**: its 0x00 is no change, so no off time starts. `$SB` goes out at once after the fault, and at the user's Resume after the local wake (L1 probes, not fixed);
- the watch is lost at a Nova restart, but no `$FE` goes out within 30 s of a start. If Nova crashes in the 250 ms after its `$FE` and the closure's report is lost again, the off time can still be up to 5 s short, once.

### D8. After the restart

- **Off time and dwell.** The off time starts at Nova's start and the dwell once every gate is open, as today. So no `$FE` within 30 s of any boot, and crash loops cannot cycle the relay faster than that.
- **Load shedding, fallback `stop`:** the gate stays closed until two live readings of each input, then the dwell.
- **Load shedding, fallback `min`:** the cap is 6 A until readings come, even if the last cap before the crash was 0. If no reading arrives within 30 s of the boot, the charge resumes at 6 A. The first reading lowers the cap at once if the house uses too much. This is an exception to "a shedding pause ends only when every needed input is live", hence the `load-shedding` delta. The owner accepted it (Q1), with two consequences to state plainly:
  1. **If no meter value ever comes, the car charges at 6 A with no time limit.** That is what this fallback means everywhere else.
  2. **A stop made through the power limit topic (0 W, for example) is forgotten until a value arrives on it** (A32). Published retained, as the guide asks, it comes back at the broker connection. This one also holds with the fallback `stop`: once the meter is live again, the configured limit applies.

### D9. Code placement and budgets

- `evse-core`: `own_pause_to_hand_over`, the lock check of the takeover, `closure_unseen`; `StartHint::UpdateHandover` is renamed `OwnPause`.
- `api`: `handover.rs` keeps the words and `note_read` (unchanged) with the cause filter in front of it, loses `handover_verdict` and `NoNote`, gains the pure decision "words to keep" from the offer, the view and the own number; `queue.rs` gains the view only.
- `firmware/esp32`: `handover_note.rs` (`take`, `judge`, `keep`, `clear`, the own number); the clear-and-queue function, called by `command_path.rs` and `reset_path.rs`; one line in `ota.rs`; two calls in `main.rs`; `restart.rs` loses its part. The `no-handover-note` test image neither reads, sets nor clears.

| Item | Bound |
|---|---|
| `release esp32` flash | + 1,000 B at most (code also leaves `restart.rs`) |
| Statics, `release esp32` | + 8 B at most; main-stack margin stays ≥ 1,000 B (1,056 B now) |
| RTC slow memory | 12 B, unchanged; `build.sh` check unchanged |
| Control loop | 20 µs worst per call |
| Flash writes | 0 |

Measured, task 2.2 (built from 58836a2a, then with 1.1, 2.1 and 2.2) [L1]:

| Item | Before | After |
|---|---|---|
| `release esp32` image | 1,242,880 B | 1,242,960 B (+ 80 B) |
| `test esp32s3` image | 1,300,816 B | 1,301,728 B (+ 912 B) |
| Main-stack margin, `release esp32` | 1,056 B | 1,088 B |
| Main-stack margin, `test esp32` | 1,088 B | 1,088 B |
| Main stack, `test esp32s3` | 93,208 B | 93,192 B |

New statics: 4 B for the own number, 16 B in the main task for the words and the cause that `take` hands to `judge`. `.data` and `.bss` of `release esp32` together still shrink by 24 B, since the texts of `NoNote` are gone.

Later work is not blocked: TLS, OCPP and TFT do not use this memory. An OCPP remote stop will have to be a pause of its own, not a gate, if it must survive a restart as a stop.

## Failure modes

Steps: N1 the control loop sets the note; N2 the control loop clears it; N3 the network side clears it before a command; N4 the network side clears it at a switch; N5 the reset; N6 the boot reads and clears; N7 the first reading decides; N8 Nova's `$FE`; W1 any wake (`$FE`, `$SB`, the end of a fault, a local wake) whose closure is not seen; W2 the pause or sleep after it (D7).

| Step | Error | Power cut, reset in the middle | Restart request | Concurrent request | Client gone, cancelled | Stale or reordered input |
|---|---|---|---|---|---|---|
| N1 | Cannot fail (RAM) | Words incomplete: no note. Same entry written again: every word intact | Restart waits as today; the note is already there | A slot open or a switch in the same critical section: not set (D4, D5) | A freed slot counts as closed: the command will never be applied | Rule 3 needs a reading received after the accepted `$FS`; a stale reading (15 s) or a link down reads "unknown": cleared |
| N2 | Cannot fail | Magic first: one store voids it. A reset before that store: the input was not acted on, no frame or answer left | As N1 | The command's own slot already cleared it (N3) | n/a | A late `$AT FE` latches the external stop, then N2, in one step |
| N3 | Queue full: the note is cleared for nothing, the control loop sets it again at its next call | Reset before the clear: the command was never queued. After it: no note | Planned restart with the command queued: no note | Two commands: each clears; the control loop waits until no slot is open | Handler dropped: slot freed, the control loop sets the note again | The control loop hung: the clear stands until the watchdog's reset |
| N4 | Switch fails and is restored: the number is the own entry's again, the control loop rewrites | Reset before the first erase: no note, external stop. Between: a note for the new entry is not accepted by the old image | Restart after the switch: the note names the new entry | Factory reset is refused after the switch (existing) | The config task owns it | A second switch names a higher sequence |
| N5 | The control loop hung for up to 15 s: the note is that old. Commands cleared it (N3); controller changes are judged by N7 | Power-on: zeroed. A supply dip that ends in cause 3 or 7: judged by the boot lock at N7 | Installer restart and unattended restart: same path | n/a | n/a | A second reset before N6: only the bootloader and `esp_hal::init` ran, the note is still there, no frame sent |
| N6 | Crash after the read and before `own_seq` is known: the words are already cleared, the next boot finds none. Unreadable `otadata`: no number, not accepted | Reset during the clear: magic is cleared first. Reset after it: no note, external stop | Restart within seconds of a boot: no note yet (D2), external stop | The control loop is not started yet | n/a | Words of an older switch: `stale`. Garbage: `none` |
| N7 | No reading within 15 s: hint dropped, external stop | As N6 | As N6 | A pause or Off accepted before the first reading stays in force over the takeover | Same | Controller awake, rebooted (seen, or shown by its boot lock), vflags unknown, or a sleep reported with the link down: hint dropped. Without a boot lock: R1 |
| N8 | `$FE` refused or lost: existing rules, one `$FE` per decision, else external stop | The note was cleared before the frame was written. The first reading decides | Same | A pause or a closing gate cancels it (existing) | n/a | Existing rules |
| W1 | Answer lost: `closure_unseen` is set when the frame is taken, whatever the answer. Refused: at most a longer wait | Nova: the flag is lost, but no `$FE` for 30 s after its start. Controller: the reboot starts the off time | As a Nova reset | A second wake sets the same flag | n/a | `$AT 03` lost, or a late 0x00: the flag stays. A 0xFE read while the `$FE` is pending is from before it: neither used nor cleared |
| W2 | `$FS` refused or lost: the off time has started at its send, the re-send starts it again | As W1 | As W1 | Gate, Off or user pause: same `pause_sent` | n/a | 0xFE with no change of state: starts the off time. Repeated 0x00: neither starts it nor clears the flag (P10). 0xFE with the relay shown closed: starts it, and again for 3 s at most |

**Cases asked for:**

| Case | What happens | Why safe |
|---|---|---|
| User pause, then crash | No note, external stop | D2 rule 1, D4 |
| Off accepted, crash before it is stored | Boots in Normal, no note, external stop | D4 |
| Off then Normal during a stop, crash before Normal is stored | Boots in Off, no `$FE` | Mode gate |
| Installer or user lowers a limit, crash | Installer limits are stored before the answer. A user limit not stored yet is lost, as at a power cut: the charge may resume at the stored one | A23; not a stop |
| External stop before or during the pause | Status "external", no note | D2 rule 1, `m2-cancelled-wake-keeps-external-stop` |
| Button press not yet read | No press asks for a stop while the controller sleeps; the button must be owned | A20 |
| Controller woken by someone between the crash and the first reading | First reading not 0xFE: hint dropped | A1 |
| Controller rebooted in between | Awake: same as above. Asleep under its delay timer: it shows the boot lock, hint dropped. Without a boot lock: R1 | A21, A27 |
| Restart or update in the first pause after a power cut | The lock is still shown: no note, external stop, a **Resume** is needed | D2 rule 4 |
| Fast crash loop | First boot consumes the note, even if it crashes before judging it; without a confirmation, the second finds none | D2, D6 |
| Slow crash loop during a stop | Each boot takes over, confirms, sets a new note. No `$FE` within 30 s of a boot | D8 |
| Crash loop caused by charging | As today: shedding pauses and resumes at each boot, at most one closure per 30 s | Not made worse |

### Invariants

- **P1.** The note is set only in a critical section where the charger offers its pause (D2) and no command is queued. [L1 1.1, 2.1]
- **P2.** After an input that ends the offer, the note is clear before any frame, snapshot or answer leaves the control loop, and before Nova's `$FE` is written. [L1 1.1, L2 5.2]
- **P3.** From before a command is queued until the charger holds it, the note is clear. There is one way to queue a command. [L1 2.1, L2 5.2]
- **P4.** Only the control loop sets the note. [review 3.1]
- **P5.** A note is accepted only by a boot from the entry it names, after a reset of cause 3 or 7. [L1 2.1, L2 5.4]
- **P6.** Over any sequence of inputs, crashes, restarts and controller reboots (delay timer included, boot lock built in and enabled), no `$FE` and no `$SB` that ends a pause is sent during a user pause or Off, or against an external stop without a later resume decision. Not covered: a sleep of the controller that Nova cannot tell from its own (R7), a stop while a `$FE` waits for a lost answer (R8). [L1 1.2]
- **P7.** No `$FE` within 30,000 ms of a Nova start. [L1 1.2, L2 5.1]
- **P8.** A note is read by one boot only, even one that crashes before it judges the note. [L2 5.3]
- **P9.** Within one Nova run, at least 30,000 ms pass between the opening of the relay, taken at Nova's pause or at the sleep that Nova reads, and Nova's next `$FE` or `$SB`, **if Nova reads the closure, a sign of it (its own or a console `$FE`, a fault, 0x00 after 0xFE), or the sleep with the relay shown closed**. Not guaranteed: the cases under "What remains" in D7, among them the third case of R8, where Nova knows of its own wake. [L1 4.1, 1.2; the relay flag rests on the source]
- **P10.** A controller that stays in 0x00 after a `$SB` is not held for ever. [L1 4.1]
- **P11.** A first reading that shows the boot lock, or no vflags, never becomes Nova's pause. [L1 1.1, 1.2]

## Risks / Trade-offs

- **R1. A controller that slept by itself while Nova was down, without showing it.** Two cases remain. (a) Its boot lock is disabled (`$FF L 0`) or not built in, its delay timer is on, and it rebooted in the seconds of Nova's crash. (b) Without any reboot, its delay timer woke it and put it back to sleep in those seconds. Nova would take that sleep for its own and send one `$FE`, 30 s later at the earliest. With a valid timer the controller goes back to sleep within about 1 s, which Nova latches as an external stop: one relay cycle. In (a) with a timer that is on but not valid (A21), **the charge would go on**. Nova never sets the timer and never disables the lock. Accepted by the safety review in this reduced form.
- **R2. Fallback `min`** can resume at 6 A before the first reading, with no time limit if none comes, and a limit sent by topic is forgotten until its next message (D8, Q1).
- **R3. A second crash soon after the first** (before the confirmation, or within the dwell with every gate open) still needs a user. Safe side.
- **R4. A new image that crashes and is rolled back** still needs a user. Safe side; the user has just started an update.
- **R5. The mark's rewrite of `otadata`** (one erase, then a write) cut by a panic leaves the sequence free to be written again by a later switch. A wrong acceptance needs, on top, an older image that never clears the note and no power cycle. Same residual as "Erased `otadata`" in `m2-ota-not-while-charging` D5. Accepted.
- **R6. The watchdog keeps RTC memory** is unverified on hardware (A11). If probe 0.2 fails, cause 7 leaves the accepted list and a hung core needs a user. Panics and restarts do not depend on it.
- **R7. The controller's own sleep with a lost report looks like Nova's pause.** Its delay timer, or a press on a button that Nova does not own, put it to sleep, and the report of that sleep, or of the wake before it, is lost. Every reading since the wake is 0xFE, or Nova's `$FS` came before the next reading: Nova takes the sleep for its own gate pause and ends it by the usual rules, so the charge may go on with no Resume. Or the controller rebooted awake before the next reading: the stop is gone (A21), as after a power cut. The same with no line lost, if the stop crosses Nova's `$FS` on the wire. Older than this change (`m1-charge-control` D5, attribution). The property of task 1.2 excludes each case by name and counts it: 0 to 3 in 10,000.
- **R8. A stop while Nova's `$FE` waits for a lost answer does not cancel the resume.** The user resumes, the answer to Nova's `$FE` and the `$AT 03` are lost, and within the 2 s of the reply timeout a press on a button that Nova does not own, or its delay timer, puts the controller back to sleep. The same if a press woke the controller, unread, and the `$FE` itself was lost. Nova reads 0xFE while the `$FE` is pending, which may be from before the wake, and keeps the resume: it sends `$FE` again, and the charge restarts once against that stop. When (L1 probes, stop 1 s after the `$FE`):
  - vehicle drawing (0x03): the `$AT fe` shows the relay closed and starts the off time, so the second `$FE` comes 35 s after the first;
  - vehicle connected but not drawing (0x02): 2 s after the first, at the reply timeout. The relay had not closed;
  - vehicle drawing, and the `$AT fe` lost too: also 2 s after the first, so 1 s after the relay opened. This is the exception in P9.

  Accepted: it needs two lost lines (three for the last case) and a stop within 2 s, and a second press ends the charge; a change in how a `$FE` settles risks a false external stop, which would cost more users. A stop after the timeout is an external stop, as usual. Older than this change (`m1-charge-control` D5, which accepts the same for `$FS`). The property of task 1.2 excludes the stop and the short off time by name, each with its own count; a boundary test holds both. No random operation loses the answer of a `$FE` that ran, so only that test reaches the third case. For later, once the flag is captured on hardware: take as a stop only an `$AT fe` with 0x0040, when the 0xFE read before it showed the relay open. Taking every `$AT fe` during a pending `$FE` would be wrong: the one of an `$SC` sent just before arrives then, and Nova's own resume would end as "paused externally".
- **R9. A press in the same few ms as a user pause.** A 0xFE already on the wire when the pause is accepted counts as read after it, so a press right then can end that pause and the charge goes on. Accepted: a race of a few ms with the user's own press.

## Migration Plan

None: no stored data. An update from today's release writes the note as before and this image reads it. Rollback: D5.

## Open questions for the owner

- **Q1. Fallback "Charge at 6 A" and a restart.** Today the guide says that charging stays paused if the last values left no room for the car. After a restart Nova has forgotten those values, so with "Charge at 6 A" the car may charge at 6 A until the first meter value, usually for a few seconds (30 s between two values, and the resume waits 30 s). With "Pause charging", the default, nothing changes. *Recommendation:* accept it and say so in the guide. The alternative is to wait for a first value after each restart, which would leave the car uncharged if the meter is also down. **Owner (2026-12-22): accepted, with the sentence in the guide.** The safety review asked to state the two consequences listed in D8; the sentence in the guide covers both (task 6.1).

## Reviews

**Safety review (0.4, 2026-12-22): gate passes with F1 to F4 folded.**
- F1, R1 was wrong ("one relay cycle"): the boot lock shows a controller reboot. D2 rule 4 and the takeover check, A1, A21, A27 to A29, P11, R1.
- F2, the note outlived early failed boots: read and clear first, judge later. D6, N6, P8.
- F3, contradiction with "A shedding pause resumes by Nova's resume rules": `load-shedding` delta, D8.
- F4, two holes in D7: 0xFE with no change of state, and what clears `closure_unseen`. D7, W1, W2, P9.
- F5, one definition of "no usable entry". A14, D5, the `firmware-update` delta. Then removed after probe 0.1: the app never sees a blank `otadata`.
- F6, one function clears the note and queues the command. D4, P3.

**Design review (0.3, 2026-12-22).**
- H2, no brownout reset is armed: the cause is a filter only. A30, D6, R1.
- M2, the own number lives in `handover_note.rs`, not in `Slots`. D5, D9.
- M4, wording of the entry that the note names. D5.
- M5, `doorbell()` order and the full list of inputs. A4, D3.
- Low, folded: the log line of D3 outside the critical section; A12 documented and "control loop" instead of "core 1" (A33); no log word nor variant for the cause (D6); the latches of D2 as a `debug_assert`; no copy in the `Turn` and no permanent timing figure (D3); implementation and test wording out of the deltas.
- Rejected, for safety: the control loop as the only writer (D4), and no clear at the switch (D5).

**Safety review 7.2 (2026-12-22): passes with S1 and S2 folded.**
- S1, the 3 s bound of the relay flag survived a link cut: a cut or a controller reboot ends the row. D7, two scenario tests.
- S2, R8 said "after the off time", which is one case of three. R8, D7, P9, and a named exclusion with its boundary in the property of 1.2.
- Accepted: a 0xFE in flight when a pause is accepted (R9); a stop that crosses Nova's `$FS` (R7).

**Found while folding.** The second consequence of Q1 does not depend on the fallback (D8). The emulated controller starts boot-locked, so the hand-over tests must see a `$SB` before the pause (from the relay's code, not run; tasks 5.1, 5.4).
