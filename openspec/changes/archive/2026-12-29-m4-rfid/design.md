# Design

## Context

Source inspection only. Decisions of the owner on 2026-12-28: a passing failure keeps a permission already given, the name comes before the badge, remote start stays an option that is off by default, and a power cut needs a new tap. Nova is assumed always present, so neither this change nor the guides cover a controller without Nova. L1 host, L2 emulated and L3 hardware checks are planned in tasks.md.

| Assumption | Evidence |
|---|---|
| Nine gates, separate Resume checks and sleeping release | `evse-core/src/constraints.rs:173`, `charger/mod.rs:1457–1492,1722` |
| The meter ignores locked presence and confirms departure on two absences | `charger/energy.rs:217–248`, `rapi/src/link/snapshot.rs:118` |
| LAN commands are open, Access has no open bit | `api-auth`, `config/src/pages.rs:4`, `api/src/mqtt/command.rs:88` |
| 560 B per record, 4,088 B per page | `config/src/codec.rs:14`, `nvs-map/src/map.rs:216` |
| No transfer timeout by default, and a timed out or dropped transfer clears the bus while blocking | esp-hal 1.3.0 `i2c/master/mod.rs:640`, `low_level/mod.rs:125–135`. PN532 polling and held cards: to check on the reader |
| Free classic pins, separate control executor, tight RAM | firmware `board.rs:3–17`, `main.rs:137–150`, `heap.rs:75–83` |
| The reader is a PN532, firmware 1.6. Left on `main` 745a00e8: 2,313 compressed UI bytes, 107,872 B of `release esp32` image | Probe 0.1 on the test charger, size reports |

## Goals / Non-Goals

After setup, a badge alone starts and stops charging offline.

## Decisions

### 1. Identify the reader first

The owner installs a diagnostic image by OTA. On classic ESP32 ask only address 0x24 on SDA21/SCL22 for [GetFirmwareVersion](https://www.nxp.com/docs/en/user-guide/141520.pdf#page=73). Require a valid PN532 reply with IC 0x32. An ACK alone identifies no model. Leave a possible MCP9808 and all other addresses alone. If unanswered, read only the RC522 version register on compatible SPI wiring (SCK18, MISO19, MOSI23, SS5, RST4 untouched). Report model or unknown, never initialize cards, change settings or reset hardware. Other SPI readers exist (upstream `docs/user/rfid.md:16–32`). Avoid a speculative second driver. An inconclusive result calls for checking the module label.

### 2. Start and stop at the reader

In `evse-core` use `Gate::Rfid` and one volatile grant, local or remote. Free access ignores the reader. An accepted start tap grants access and requests a start together. Permission alone would leave a paused driver needing the UI. Before connection the grant expires at 60 s monotonic, long enough to fetch the cable. Bind it to a car only on settled presence, seen in a fresh reading with the link up: the presence value alone survives a link cut and could name a car that left. Use the meter's existing unplug decision once bound; a departure clears only a bound grant, so a tap between the two absence reads of the car before stays timed. Never extend the window by polling.

Tap the same badge again to stop a charge or cancel a pending start, even before plug-in. Revoke permission and end Boost immediately. A different badge cannot interrupt another driver's charge. For a remote start any known badge can stop it. After a stop any known badge can start again. If a user pause, external stop or reached limit already prevents charging, the eligible tap resumes instead. A local resume takes ownership of a remote grant.

| Situation | Tap |
|---|---|
| Access free | ignored |
| No grant, and link not up, state stale, reset latch taken or tap older than 1000 ms | ignored |
| No grant, known badge | start |
| Grant, eligible badge, last state 0xFE or 0x00 with fresh readings, and user pause, external stop or reached limit | start; if refused, nothing changes |
| Grant, eligible badge, anything else, whatever gates are closed, link down, stale state, latch or late tap included | stop |
| Grant, other badge | ignored |

Eligible is the granting badge, or any known one for a remote grant. A stop is never refused nor lost: with the link down, permission and Boost end at once and the pause follows when the link returns. While the relay may still be closed (0x01 to 0x03, a pause sent and not yet answered) a tap is a stop, as for the front button. A wake that Nova has not read yet cannot count: in a user pause the tap is then a start, which changes nothing at the relay, and the next tap stops the charge.

### 3. Compose with charging policy

In the charging core evaluate a badge start as explicit Resume with provisional permission. End a user pause, external stop or reached limit on acceptance. Keep unfinished limits. Skip automatic dwell. Defer through the 30 s minimum off time as for Boost. Keep Schedule and Solar waits, since forcing Boost could buy unwanted grid energy. Refuse starts during a reset, when disabled, and behind any closed gate other than RFID, session limit, schedule and below minimum; a stale fault reading counts as a fault. A load shedding stop, or any other cap below 6000 mA, does not refuse a badge start: the driver has gone when the oven stops, so permission is granted. While below minimum is the only gate beyond waits, a pending badge start becomes Nova's own pause (`RunLatches::wait`), at the tap or later during a deferral, and ends by the usual resume rules; `cancel_resume` would latch the external stop again. A remote Resume stays refused there, its user can try again. Cancel pending wakes on revocation or reset: the latch revokes any grant whose wake has not been sent, and badge and remote starts clear the button's undo. A closed RFID gate counts like a reached limit for the minimum off time, also before the `$FS` it caused is read. Only the RAPI owner reconciles sent wakes. Guard console `$FE` at acceptance and transmission.

Remote start defaults off. Only HTTP Resume (including the app) or live MQTT `charge_enabled=ON` (including Home Assistant, commands enabled) may substitute. Reuse the public Resume route. Any client reaching the local API, including via the setup network, can then start. Keep ordinary Host, Origin and MQTT guards. Never turn a button, mode change, message delivered with the retain flag or Boost into a grant.

Remote starts require a healthy reader and fresh unlocked connected presence. Only the `Command::Resume` arm judges a resolution with RFID removed, after checking eligibility; `resume_check` itself does not change, since Boost and the button share it. Judge again after `evaluate`, as Boost does, return the refusal, and only then clear the limit and commit permission, also when nothing had to resume. Keep ordinary remote timing refusals and existing badge ownership. A remote grant stays through a reader failure like a local one. Disabling remote start revokes it. Publish `charge_enabled` OFF for an RFID block so the switch can request ON.

### 4. Restarts and absence

Load policy before the first target. The grant follows the connection of the vehicle. Clear it on the meter's confirmed unplug, granting badge removal, required flag change, controller reboot and any Nova restart (OTA and power loss included). Persisting it could authorize a different car.

A failed reader, a link cut and a stale state keep the grant. Ending it there would stop a night's charge for a disturbance of a few seconds, with nobody at the charger to tap again. Keeping an existing permission grants nothing new. The pause command, unplug and Access still end the charge. After a link cut the same unplug rule decides from fresh readings, and the existing reboot detection covers a controller that restarted unseen. Do not accept a start by tap or a remote start while the link is down or stale. A removed badge is published as a revoked slot that control must take, so a new badge stored in the same slot never inherits its grant.

An update hold alone uses the existing gate. Hand-over preserves only pause ownership. A single badge start can resume an external sleep without a hint.

A controller booting locked waits for `$SB`. Extend only `pause_unlocks` in `evse-core` to count RFID among eligible waits so the vehicle becomes visible. Keep confirmed sleep, current, minimum off time, button and timer guards (`rapi-link`, “A paused controller may be unlocked asleep”). This releases the lock while asleep without `$FE`. Keeping it locked throughout would hide plug-in from remote Resume. Where release is barred the car stays hidden: a badge still starts at once in Normal, but in a wait for sun, a slot or load shedding its tap expires at 60 s. The console restart of a controller without boot lock can close the relay for about a second before Nova pauses it, as a power return does: accepted, it needs the installer.

### 5. Storage and privacy

Use one fixed `config` record (key 9, version 0x80, map code 0x90). Optional entries could disappear on downgrade. Reserve 560 B. Two flags and 16 fixed slots, each with two length bytes, exact [4/7/10-byte UID](https://www.nxp.com/docs/en/application-note/AN10927.pdf#page=3) and up to 20 UTF-8 bytes for the unique name, plus envelope give 6 + 2 + 16 × 32 = 520 B. An empty slot has two zero lengths, so removing a badge moves no other. No integer conversion. `largest_items` grows from 2,704 to 3,280 B including framing. Widen `check::Keys` and follow Vehicle for old maps and the image mark. Keep access separate from installer limits so badge corruption leaves those limits readable. Like the vehicle record, an unreadable RFID record does not keep an image from being confirmed: recovery needs a confirmed image, and blocking the mark would be a dead end.

Keep the one list in `ConfigManager`. Stage only the small change (add, remove or flags) and build the record when its store starts. Budget at most 1,200 B of new static RAM.

A badge number can be copied. This is home access control, unsuitable for strong security. Keep numbers out of every interface, even authenticated responses. Defer attribution. History is public and its eight spare bytes cannot hold a name. Looking up a reused name or slot later could misidentify someone.

### 6. Management and feedback

Reuse Access and installer sessions in `api`. The installer types the name, then has 60 s to present the badge. The first new badge is stored at once under that name. Presenting first and naming after would need a draft, a private handle per tab and a Save step, and typing would eat the 60 s. Nova holds one scan. A second page gets 409, and either page may cancel. Consume every tap of a scan locally. A 4-byte number starting with 0x08 is random at each presentation (most phones, ISO 14443-3): it is not stored and the addition fails. A 4-byte number starting with 0x88 is refused the same way: it is the cascade tag, so only a part of a longer number. Poll GET during Add for the seconds left and the result. Delete by unique name. If a stranger's badge was stored by mistake, the name in the list shows it and Remove undoes it.

Reuse existing controls and translations. Use “Add badge / Ajouter un badge” and “Start without badge / Démarrer sans badge”. Confirm with “Anyone on this network can start without a badge from the web page, and through MQTT if commands are enabled. At the charger, a badge is always needed. / Toute personne sur ce réseau pourra démarrer sans badge depuis la page web, et via MQTT si les commandes sont activées. Sur la borne, il faut toujours un badge.” Show “Tap badge / Badge SVP” or “RFID error / Erreur RFID” on line one, after a user or external pause and before a reached limit: one tap ends both. A tap wakes LEDs and backlight. Keep line two, violet pause and fault red. Show “Unknown badge / Badge inconnu” for 5 s on Charge and in place of the LCD prompt.

The person who adds a badge stands at the reader, not at the page (owner's bench test, 2026-12-29). The first line follows the addition: “Tap new badge / Badge a ajouter” while it waits, then for 5 s, or until the next tap, “Badge added / Badge ajoute” once stored, “Already stored / Deja enregistre”, or “Badge not added / Badge non ajoute” (expired, failed store or reader, badge that cannot be stored). Nothing for a cancelled one. It comes ahead of every state but a fault and a stale state, a charge under way included: it lasts 65 s at most and an installer asked for it. The backlight stays lit meanwhile, the LEDs are left alone. The one source is `Enrollment` on core 0, read by the `led` task: nothing reaches control.

The UI must stay under its 131,072 B limit. If needed, cut in this order: the seconds left, the separate unknown-badge text on Charge, long explanations (moved to the online help).

### 7. Reader isolation

The PN532 driver reads ISO 14443-A badges through a small interface reporting empty, UID or error. Poll even in free mode for setup, showing reader faults only on Access. Use `no_std` and the async I2C of esp-hal 1.3 in an ordinary Embassy task on the existing core 0 executor. Control has its own executor and never waits for it. After a transfer timeout the HAL clears the bus and can hold its caller for 50 ms (`i2c/master/low_level/mod.rs:570`). The network can bear that once per 5 s retry. A thread of its own would cost a stack of several KB, while free heap was at worst 500 B over its 73,728 B bar. The HAL has no transfer timeout by default: set `SoftwareTimeout::Transaction`. Never wrap a transfer in `with_timeout`, since dropping it also blocks to clear the bus. Stop at the first failed transaction until the next 5 s retry, so that a retry blocks once; only the refused address of a command is tried a few times, 5 ms apart, since the PN532 may refuse it right after an exchange. A bus error alone waits 5 s: a frame or reply error costs no blocking and is retried at the next poll. A badge read before the field could not be switched off still counts, and the next poll sets the reader up again. Polls start 250 ms apart. Set the PN532 up with `SAMConfiguration` and a finite number of activation tries, so that every poll completes; switch its field off between polls, so that a held card answers each one. Release the bus between transactions. The task's RAM comes from the UART log pipe, cut from 4 KiB to 2 KiB on the classic chip: the release image had 368 B of main stack over its floor. A classic boot then loses part of the RAPI handshake lines in the UART copy; the console ring keeps them.

The same badge toggles, so one missed read must not count as a new tap. The field is clear after at least 3 empty polls in a row spanning at least 1000 ms. A failed poll restarts the count. A different number seen without a clear field is ignored (two cards in a wallet). Require a clear field before arming, including at boot and after recovery.

GPIO22 does not exist on ESP32-S3: only the hardware `esp32` images hold the driver, selected as the LED driver is. Emulator images use a simulated reader behind the same interface.

The driver is Nova's own, on `embedded-hal-async`, with no new dependency. The only established crate, `pn532` 0.5.0 (MIT OR Apache-2.0), was read and set aside: its async mode keeps the I2C transfers blocking, waits for the reader in a loop with no pause and no deadline, and its frame parser is private. Nova needs five commands: firmware version, `SAMConfiguration`, retries, field on or off, and one card search.

Match on core 0 and share one cell with control: both flags, record health, time of the last completed poll, revoked slots, and one tap (slot and time). No queue: the latest tap wins and control refuses a start older than 1000 ms. Under the same lock, the start of a scan, or an edit that changes the slot of the tap, makes the waiting tap too old for a start. The tap stays, since it may be a stop. Control reads the cell every turn and before each command, so a stored policy is in force for the next Resume. It never waits for I/O.

- A revision goes with each flag. A change of the required one drops any grant, a change of the remote start one drops a remote grant only, so off then on between two turns cannot keep one. A stored change that alters neither flag moves no revision.
- Under one lock, control takes the revision and the revoked slots before the tap, and clears the last two. Revoked slots add up until taken. For a command it takes the queue entry first, then the cell.
- Core 0 publishes a change only after its store succeeded. Core 0 matches and publishes with no `.await` between.
- Times are `u64` ms of the common clock. A time later than the one control read has age 0.
- The cell and the `Charger` start as access required, remote start off, reader not ready, until boot has read the record; an absent record means free access.
- A tap or an edit raises `CORE1_WAKE`.

Exact bounds: a tap grants for ages under 60,000 ms, judged before binding, and a start needs an age of at most 1000 ms. The expiry is one of the charger's next deadlines. Reader failure is judged on both cores from the age of the last completed poll, over 10,000 ms or none since boot, so that one failed exchange and its retry show nothing and a hung task reads as failed. Without a grant the gate stays closed. Recovery restores readiness alone. Only an explicit installer change restores free access. A permissive fallback would silently defeat the badge requirement.

## Risks / Trade-offs

| Action | Error or stale input | Power cut or restart | Concurrent request or lost client |
|---|---|---|---|
| Tap or Resume | Reject stale taps, reevaluate gates before wake | Forget grants | Apply in control order, retain command cancellation rules |
| Scan | Refuse a used name or a full list, keep the old list on a failed store | Scan forgotten, old or new record | Second page refused, abandoned scan ends at 60 s |
| Store, remove or switch | Keep old policy on failed write, block on corruption | Atomic old or new record | Serialize writes, finish accepted store despite disconnect, a queued tap of an edited slot can only stop |
| Grant | Expires at 60 s, binds only on a fresh reading, survives a link cut | Forgotten | Policy revision and revoked slots before the tap |
| Boot load | Access closed until read; unreadable stays closed, absent is free | Same | Nothing accepted before |
| Console wake | Refused while RFID is closed, at submission and at the pick | Forgotten | Reevaluated before the frame |
| Reset | Retry failed erase | Off stored first | Refuse changes during reset |

`m3-disable-while-paused`, still in progress, adds a state where presence is unknown. The change that lands second adds that case.

A vehicle swap missed between controller observations, or during a link cut, is invisible. Accepted: it needs a known badge just before.

A controller that reboots during a link cut, its report lost and its boot lock not released since the boot before, shows nothing of that reboot (accepted in `m1-charge-control` D5). The permission stays then, for 60 s at most without a car, else until the unplug.

One tap waits for control at a time. A second known badge tapped before control has read the first replaces it, so a stop can be hidden. Accepted: the field must be clear for 1 s between two badges, so control would have to be late by more than 1 s.

Accepted storage residuals. A trailer byte 0x00 of the last written item read as 0xFF (8 bits) looks like a cut store: the previous RFID record is used, or none. Damage during a migration to a record not yet copied leaves no RFID record, a double fault. A collection that loses the record altogether (flash fault) latches the map and the next boot finds none. No record means free access.

## Migration Plan

Implement after `m4-session-history` is archived. Both change the factory reset requirement, and the delta here already starts from its text.

Absent record means free access. Create no new item before image confirmation so trial rollback remains readable. Warn that downgrading to firmware without RFID may remove protection.
