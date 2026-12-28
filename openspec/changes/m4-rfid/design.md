# Design

## Context

Source inspection only. L1 host, L2 emulated and L3 hardware checks are planned in tasks.md.

| Assumption | Evidence |
|---|---|
| Nine gates, separate Resume checks and sleeping release | `evse-core/src/constraints.rs:173`, `charger/mod.rs:1457–1492,1722` |
| The meter ignores locked presence and confirms departure on two absences | `charger/energy.rs:217–248`, `rapi/src/link/snapshot.rs:118` |
| Boot lock and heartbeat act independently | `rapi/src/link/mod.rs:1088`, controller `J1772EvseController.cpp:1309,2411`, `rapi_proc.cpp:496,614` |
| LAN commands are open, Access has no open bit | `api-auth`, `config/src/pages.rs:4`, `api/src/mqtt/command.rs:88` |
| 560 B per record, 4,088 B per page | `config/src/codec.rs:14`, `nvs-map/src/map.rs:216` |
| Free classic pins, separate control executor, tight RAM | firmware `board.rs:3–17`, `main.rs:137–150`, `heap.rs:75–83` |
| Reader unknown, PN532 likely. Budget estimates after history are 2,000 compressed UI bytes and 118 KB of image | Owner estimates, unverified until probe and size reports |

## Goals / Non-Goals

After setup, a badge alone starts and stops charging offline.

## Decisions

### 1. Identify the reader first

The owner installs a diagnostic image by OTA. On classic ESP32 ask only address 0x24 on SDA21/SCL22 for [GetFirmwareVersion](https://www.nxp.com/docs/en/user-guide/141520.pdf#page=73). Require a valid PN532 reply with IC 0x32. An ACK alone identifies no model. Leave a possible MCP9808 and all other addresses alone. If unanswered, read only the RC522 version register on compatible SPI wiring (SCK18, MISO19, MOSI23, SS5, RST4 untouched). Report model or unknown, never initialize cards, change settings or reset hardware. Other SPI readers exist (upstream `docs/user/rfid.md:16–32`). Avoid a speculative second driver. An inconclusive result calls for checking the module label.

### 2. Start and stop at the reader

In `evse-core` use `Gate::Rfid` and one volatile grant, local or remote. Free access ignores the reader. An accepted start tap grants access and requests a start together. Permission alone would leave a paused driver needing the UI. Before connection the grant expires at 60 s monotonic, long enough to fetch the cable. Bind on fresh unlocked presence before expiry. Use the meter's existing unplug decision once bound. Never extend the window by polling.

Tap the same badge again to stop a charge or cancel a pending start, even before plug-in. Revoke permission and end Boost immediately. A different badge cannot interrupt another driver's charge. For a remote start any known badge can stop it. After a stop any known badge can start again. If a user pause, external stop or reached limit already prevents charging, the eligible tap resumes instead. A local resume takes ownership of a remote grant.

### 3. Compose with charging policy

In the charging core evaluate a badge start as explicit Resume with provisional permission. End a user pause, external stop or reached limit on acceptance. Keep unfinished limits. Skip automatic dwell. Defer through the 30 s minimum off time as for Boost. Keep Schedule and Solar waits, since forcing Boost could buy unwanted grid energy. Refuse starts in Off, during reset, when disabled or blocked by protection. Cancel pending wakes on revocation or reset. Only the RAPI owner reconciles sent wakes. Guard console `$FE` at acceptance and transmission.

Remote start defaults off. Only HTTP Resume (including the app) or live MQTT `charge_enabled=ON` (including Home Assistant, commands enabled) may substitute. Reuse the public Resume route. Any client reaching the local API, including via the setup network, can then start. Keep ordinary Host, Origin and MQTT guards. Never turn a button, mode change, message delivered with the retain flag or Boost into a grant.

Remote starts require a healthy reader and fresh unlocked connected presence. Commit permission only with an accepted Resume. Keep ordinary remote timing refusals and existing badge ownership. Disabling remote start revokes a remote grant. Publish `charge_enabled` OFF for an RFID block so the switch can request ON.

### 4. Restarts and absence

Load policy before the first target. Persisting permission could authorize a different car. Clear permission on granting badge removal, reader failure, required flag change, any Nova restart (OTA and power loss included), controller reboot, stale state or link loss. An update hold alone uses the existing gate. Hand-over preserves only pause ownership. A single badge start can resume an external sleep without a hint. Do not accept a tap while the controller link is down or stale.

A controller booting locked waits for `$SB`. Extend only `pause_unlocks` to count RFID among eligible waits so the vehicle becomes visible. Keep confirmed sleep, current, minimum off time, button and timer guards (`rapi-link`, “A paused controller may be unlocked asleep”). This releases the lock while asleep without `$FE`. Keeping it locked throughout would hide plug-in from remote Resume. Where release is barred, the timed local badge still works.

Both guides must recommend keeping boot lock enabled. It cannot cover a Nova-only reboot or a controller already unlocked. With Nova absent or starting, an unlocked controller can start or continue without a badge. A configured heartbeat can lower current to 6 A on expiry, never stop charging. Nova requests pause once it regains control. Do not promise continuous enforcement.

### 5. Storage and privacy

Use one fixed `config` record (key 9, version 0x80, map code 0x90). Optional entries could disappear on downgrade. Reserve 560 B. Two flags, count, 16 entries with two length bytes, exact [4/7/10-byte UID](https://www.nxp.com/docs/en/application-note/AN10927.pdf#page=3) and up to 20 UTF-8 bytes for the unique name, plus envelope give 6 + 3 + 16 × 32 = 521 B. No integer conversion. `largest_items` grows from 2,704 to 3,280 B including framing. Widen `check::Keys` and follow Vehicle for old maps and the image mark. Keep access separate from installer limits so badge corruption leaves those limits readable.

A badge number can be copied. This is home access control, unsuitable for strong security. Keep numbers out of every interface, even authenticated responses. Defer attribution. History is public and its eight spare bytes cannot hold a name. Looking up a reused name or slot later could misidentify someone.

### 6. Management and feedback

Reuse Access and installer sessions in `api`. Poll GET during Add. A random handle returned only to the initiating page binds one RAM draft to its session for 60 s including Save. Session alone cannot distinguish tabs. The first new badge freezes the draft. Consume all enrollment taps locally. Reject concurrent edits. Delete by unique name. Explicit Save prevents abandoned enrollment.

Reuse existing controls and translations. Use “Add badge / Ajouter un badge” and “Start without badge / Démarrer sans badge”. Confirm with “Anyone on this network can start without a badge. This includes MQTT if commands are enabled. / Toute personne sur ce réseau pourra démarrer sans badge, y compris via MQTT si les commandes sont activées.” Show “Tap badge / Badge SVP” or “RFID error / Erreur RFID” on line one with the usual current. A tap wakes LEDs and backlight. Keep line two, violet pause and fault red. Show “Unknown badge / Badge inconnu” for 5 s on Charge and in place of the LCD prompt.

### 7. Reader isolation

The PN532 driver reads ISO 14443-A badges through a small interface reporting empty, UID or error. Poll even in free mode for setup, showing reader faults only on Access. Use `no_std`, esp-hal 1.3 and a low-priority esp-rtos thread on core 0 independent of Wi-Fi. HAL recovery can occupy a caller for 50 ms (`i2c/master/low_level/mod.rs:570`), so isolate it from the network and control Embassy executors. Use hardware timeouts on transfers and finite PN532 polling, yield between polls, release the bus between transactions and retry after 5 s on failure. Never spin on stuck SDA/SCL. Require a clear field before arming, including after recovery.

Keep one list on core 0. Match there and send the matched slot and tap time to control. Publish policy and reader health as levels before commands. Flush pending taps on list edits, enrollment boundaries and link loss. Keep slots stable on unrelated removals. Control never waits for I/O. Expire health after 2 s without a completed poll. On error, overflow or worker failure close required access and discard pending taps. Automatic recovery restores readiness alone. Only an explicit installer change restores free access. A permissive fallback would silently defeat the badge requirement.

## Risks / Trade-offs

| Action | Error or stale input | Power cut or restart | Concurrent request or lost client |
|---|---|---|---|
| Tap or Resume | Reject stale taps, reevaluate gates before wake | Forget grants | Apply in control order, retain command cancellation rules |
| Scan or save | Reject wrong handle or expired session | Lose draft | Second page refused, abandoned draft expires |
| Store, remove or switch | Keep old policy on failed write, block on corruption | Atomic old or new record | Serialize writes, finish accepted store despite disconnect, discard queued taps on edit |
| Reset | Retry failed erase | Off stored first | Refuse changes during reset |

A vehicle swap missed between controller observations is invisible. Document this limit.

## Migration Plan

Absent record means free access. Create no new item before image confirmation so trial rollback remains readable. Warn that downgrading to firmware without RFID may remove protection.
