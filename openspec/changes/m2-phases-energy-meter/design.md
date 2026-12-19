# Design: m2-phases-energy-meter

## Context

See proposal.md for the motivation. Design review 0.1 (2026-12-18) found four blocking issues (B1–B4) and fourteen to fix (S1–S14). This revision answers them. Owner decisions of 2026-12-18:
- The import replaces the total and is allowed only on first use or after a meter reset.
- No downgrade below this change is planned or supported during development: no unit runs Nova for users.

## Assumptions

| # | Fact the design relies on | Evidence |
|---|---|---|
| A1 | `config` and the `ConfigManager` run on core 0, in the `config` task. That task observes the snapshot core 1 publishes | `firmware/esp32/src/config_task.rs:1-12`, `:149-158` |
| A2 | Core 1 publishes the snapshot every 500 ms, and the link polls `$GG` every 1000 ms. A core-0 observer can therefore miss single `$GG` readings while a flash store runs | `crates/api/src/state.rs:266`, `crates/rapi/src/link/config.rs:26` |
| A3 | `ChargerState` already carries `link`, `status`, `measured_current_ma` (with `observed_at_ms`) and the vehicle presence | `crates/evse-core/src/charger/types.rs:191-230` |
| A4 | `SCHEMA_VERSION` is one constant for every record kind | `crates/config/src/record.rs:24`, `:214-221`, `:303`; `manager.rs:568-581` |
| A5 | `map_code` gives each key two of four bits set (0x03, 0x05, 0x06, 0x09, 0x0A). 0x0C is the last free code. `KEY_SLOTS = RecordKey::ALL.len()` | `crates/nvs-map/src/map.rs:163`, `:184-192` |
| A6 | After a collection changes a record, only User and Installer are neutralized. The others keep the older value under the read-only latch (`storage_read_only`) | `crates/nvs-map/src/map.rs:244-250` |
| A7 | Until the image mark (about 30 s after boot), new formats wait. An existing record is rewritten in the version it was read in | `crates/config/src/formats.rs:1-31`, `:104-119` |
| A8 | Every restart goes through `restart.rs`. It waits at most 2000 ms (60 s when unattended) for a snapshot taken after the request, no `Op` in flight, and no user write due | `firmware/esp32/src/restart.rs:1-15`, callers in `ota.rs`, `wifi.rs`, `reset_path.rs`, `config_task.rs` |
| A9 | `factory_reset()` ignores later `observe_settings` calls through `self.reset` | `crates/config/src/manager.rs:698-701`, `:800` |
| A10 | The controller opens its own session when the vehicle connects and adds that session to `$GU`'s total only when the vehicle disconnects. It keeps counting while Nova runs | `../open_evse/firmware/open_evse/EnergyMeter.cpp:23-35`, `:106-122` |
| A11 | The Off bound behind another record's collecting store is ≤ 720 ms (L2) and about 0.6 s (L3); a collecting store takes 621–657 ms. In the degraded case (low heap) the bound is 5000 ms, and a collecting store took 3.3 s at rest. The collecting time of the energy record itself is not measured. With the sixth key (`Energy`) a collecting store makes up to 21 write and erase calls (18 with five keys; reads 56 → 57, logical reads of the collecting installer store 9,271 → 10,659, `wear.rs`). At 20 ms or more per call a reviewer estimated about +60–70 ms, so an Off behind another record's collecting store goes from ≤ 720 ms to about 780 ms at L2, under the 1000 ms bound. Measured by L2 task 6.5 (2026-12-19, esp32s3 `test` image, esp-emu guest time, six keys, aged image): a collecting energy store took 441 ms (21 calls, 1 erase) and the Off queued behind it was stored 500 ms after the store began (450 ms after the request; worst core-0 lag 10.4 ms); behind a collecting installer store, 500 ms (six keys) and 492 ms (four keys, v2 record). The ~780 ms estimate is not reached; the L2 test asserts ≤ 1000 ms. L3 is not measured | m1-config design D6 ("Write semantics", "Flash stall"), as archived; task 2.8 |
| A14 | The firmware marks a new image only if every record of `RecordKey::ALL` is readable (`records_readable`) | `firmware/esp32/src/validity.rs:196-200` |
| A15 | `next_op` ends with `self.user.pending()?` and `due_ms()? > now`, so a check appended after them is never reached when no user write is due | `crates/config/src/manager.rs:1009-1013` |
| A12 | Right after the controller boots with a vehicle plugged, `$GS` can show state 0x00 or 0xFE with the EV-connected flag (0x0100) clear. The flag is set only by `ReadPilot()`, which `Init()`, POST and the boot-lock loop never call. A boot-locked controller (vflag 0x4000) stays like this until `$SB`, so the resync's own `$GS` can see it. After the first `Update()` the flag is right, in sleep too. A state of 0x01 with the flag clear and a vehicle plugged was not found. Whether 9.x differs is unverified | probe 0.2, L1: `../open_evse/firmware/open_evse/J1772EvseController.cpp:1135-1136`, `:1341`, `:1410-1441`, `:1471-1477`; `main.cpp:2503-2510`; `rapi_proc.cpp:841-846` |
| A13 | `reports: Deque<Completion, 4>`, one completion per record kind with jobs | `crates/config/src/manager.rs:397-398` |
| A16 | **Heap with long-lived slots, re-baselined (2026-12-19, owner option "a"; supersedes the figures of `m1-web-ui` D19, which stay as archived).** Every row is 6,556 B under D19's, the same on all rows: **6,204 B** `m1-setup-network` D8 (the access point's boxed socket set 3,920 B and `DnsState` about 2.2 KB, taken at boot), **256 B** this change (hub session slots +64 B each, four slots), **96 B** earlier changes. Measured at L2 on the esp32s3 `test` image with the test's own method (`tests/l2/test_stream_heap.py`, `/debug/stats` 6 s after each change; emulated, the classic chip is L3), free / `min_free` in B. Station: idle 75,068 / 70,972; 1 stream 69,532 / 68,692; 2 streams 63,996 / 63,156; 3 streams 58,460 / 57,620; 4 streams 52,924 / 52,084; 4 streams and an upload refused 503 `too_many_clients`; **3 streams and an upload refused 503 `busy`** (58,460 free at admission against the 61,773 B it needs: work block 5,544 + reserve 56,229), the streams stay up and the unit does not reset; 2 streams and an upload running 54,060 (the upload costs 9,936 B); everything closed 75,068. Access point (one slot): idle 68,252 / 64,156; 1 stream 62,716 / 61,876; 1 stream and an upload refused 503 `too_many_clients`; an upload alone running 58,316. The lowest `min_free` of the ladder (52,084 B) is 19,316 B over the 32,768 B floor, which every row still asserts. **Requirement (owner 2026-12-19): an upload is admitted beside 2 event streams on a station unit** (HA plus the client doing the update). Measured margin: 63,996 B free at rest with 2 streams, 2,223 B over the 61,773 B an upload needs (about 1.9 kB at admission, which reads about 300 B under the rest figure: the request in flight holds its buffers). The 2-stream row of `test_stream_heap.py` asserts it: the upload is accepted, runs, and `min_free` holds the 32,768 B floor. **3 streams and an upload is a measured refusal, not a requirement**: 503 `busy` (58,460 B free, 3,313 B short), a clean refusal per `m1-ota` D4 (no reset, streams stay up, the upload is accepted once a stream closes, which the test checks). The UI of the person uploading closes its own stream first (`m1-web-ui` D2), so from the UI the upload also runs with HA and 2 other viewers. A separate OpenSpec change will recover the access point's heap (D8 boxes) and with it the 3-stream upload | `tests/l2/test_stream_heap.py` (both tests pass on 2d63b2bc with the new `busy` row); `m1-setup-network` design D8; `m1-web-ui` design D19 (archived) |

## Goals / Non-Goals

**Goals**
- Counting that cannot lose observations to core scheduling.
- Persistence and the reset or import on one core, so a stored value is never overwritten by an older one.
- Wear within the plan's ≥ 20-year target.

**Non-goals**
- Measured voltage, per-day totals, energy while Nova is down.
- Support for a downgrade below this change.

## Decisions

### D1. Counting on core 1, the meter on core 0 (answers B1, S6; round 2 B5)
- **Core 1.** The `Charger` integrates. It publishes in `ChargerState` `EnergyCounters`, which live in RAM only, start at 0 at boot and are never reset:
  - `energy_nj: u64` and `charge_ms: u64`, wrapping, counted since boot;
  - `plug_ins: u32`, the number of plug-ins seen since boot (D3);
  - `at_plug_in: Option<(u64, u64)>`, the `energy_nj` and `charge_ms` values at the last plug-in;
  - `presence: Option<bool>`, debounced (D3);
  - `settled: bool` = `presence.is_some()`, no unplug pending, and the latest post-resync reading gave a presence equal to `presence`. A reading with state 0x00 or vflag 0x4000 makes it false.
  
  It also publishes `power_w`.
- **Core 0.** `evse-core::energy::Meter` (`no_std`, pure) is owned by the `ConfigManager`; `config` already depends on `evse-core` (`crates/config/Cargo.toml:13`). Each turn, `observe_energy(now_ms, read_at_ms, &counters)`:
  1. ignores a snapshot whose `read_at_ms` is not later than the previous one;
  2. takes the wrapping deltas from the previous counters, starting from zero at boot (the same boot as core 1). A delta above `260000 mV × 80000 mA × 3 × (Δread_at + 3000 ms)` nJ is discarded: the meter takes a new baseline and logs it, then still runs steps 4 and 5, which do not depend on the baseline;
  3. adds the energy and time deltas to the total;
  4. when `plug_ins` advanced, sets the session to exactly `counters − at_plug_in` and opens it. This holds whatever happened inside the window, including an unplug, so energy before the plug-in never enters the new session. If a session was open, that plug-in implies its close, so the close-save is triggered too. Otherwise it adds the deltas to an open session;
  5. reconciles: `presence = Some(false)` with an open session closes it and saves now. `presence = Some(true)` with a closed session and no new plug-in (only possible after a Nova boot) opens a session from the current counters.
- The meter keeps nJ and ms remainders; only the record uses mWh and s, so rounding never builds up (the ±1 Wh scenario runs through the meter, task 1.4).
- Reset and import apply in the manager when their store completes. No command crosses cores, and a periodic save is built from the meter the manager owns, so a value read before a reset or import is never stored after it.
- HTTP handlers read the meter values under the existing short `ConfigManager` lock (`config_task.rs:1-8`). The state takes `energy` from it and `power_w` from the snapshot.
- Rejected:
  - the whole meter on core 0 (it would miss `$GG` steps during flash stores, A2);
  - the whole meter on core 1 with an epoch (a cross-core apply that can be dropped);
  - bare plug-in and unplug counts (their order inside one window is lost; round-2 B5).

### D2. Integration on core 1 (answers S1, S9)
- A step happens on each new `$GG` observation (`observed_at_ms` later than the previous one). Conditions:
  - the link is `Up` and the resync of this generation is done;
  - the status reading is fresh (the charger's existing status maximum age, `crates/evse-core/src/charger/inputs.rs`) with state 0x03.
- `dt = min(obs − prev_obs, 3000 ms)`. `prev_obs` is cleared whenever the link is not `Up`.
- Current:
  - from 0 to 80000 mA, it adds `V_mV × I_mA × phases × dt_ms` nJ (mV × mA = µW, and µW × ms = nJ). The worst step is 260000 × 80000 × 3 × 3000 ≈ 1.9e17;
  - a negative current, or one above 80000 mA, adds no energy, but `dt` still adds to `charge_ms`.
- `energy_nj` wraps (u64, about 5 MWh). Core 0 subtracts with wrapping arithmetic.
- `power_w = V_mV × I_mA × phases / 1_000_000` (S1). Its age and staleness are those of the current reading. It is `None` when the current is negative or above 80000 mA.

### D3. Presence and plug-ins on core 1 (answers S12; round 2 B5)
- **Readings.** A reading is a status observation (`$GS`, or `$AT`, which carries state and vflags) taken while the link is `Up`, after the resync of the current generation. A reading with state 0x00 or the boot-lock vflag 0x4000 gives no presence (A12).
- **Raw presence:** state B or C, or the EV-connected flag in state A or sleeping (the existing `vehicle_connected` rule).
- **Debounced `presence`**, held in `Charger` fields:
  - one reading with a vehicle sets it to `Some(true)` and clears `pending_unplug_since`;
  - a reading without a vehicle sets `pending_unplug_since` if it is unset. A second, later reading without a vehicle sets `presence = Some(false)`;
  - a sync generation change clears `pending_unplug_since`, so readings across a controller reboot never combine.
- `presence` is `None` only from boot until the first reading. It keeps its value across a link loss, so an unplug during an outage is seen by the first two readings after the resync.
- **Plug-ins.** `presence` going from `Some(false)` to `Some(true)` increments `plug_ins` and records `at_plug_in`. `None → Some(true)` is not a plug-in: core 0 handles the boot case (D1, step 5).
- **After a Nova boot,** the saved `session_open` is matched against the debounced presence. A power cut that restarts Nova and the controller together, with the A12 reading first, therefore keeps the session: a single reading without a vehicle never closes it.
- **Cost:** an unplug is seen about one status poll later (an `$AT` usually arrives first). An unplug and replug between two readings stays one session. So does a vehicle swapped during a link loss, a controller reboot or Nova downtime.
- **Before the first reading:** energy counted between the end of the resync and the first post-resync reading (presence `None`) goes to the open saved session after a Nova boot, or to the total only if the saved session is closed. This matches the spec's restart scenarios.

### D4. The `energy` record (answers S2, S3, S5)
- `RecordKey::Energy = 6`, `map_code` 0x0C. `KEY_SLOTS` follows `RecordKey::ALL`. A 7th kind will need a new code scheme; this is noted in `map.rs`.
- Record versions per kind, `current_version(key)`: Installer is 2, the others 1 (A4).
- Payload `EnergyV1 { total_mwh: u64, session_mwh: u64, session_time_s: u32, session_open: bool, importable: bool }`, postcard, at most about 33 bytes.
- `importable` is true for a meter never saved and after a reset, and false after an import.
- Before the mark, energy writes wait (A7). The meter keeps counting in RAM.
- Absent: 0, closed, importable, no warning. Unreadable: the same plus `energy_meter_unreadable`, until a save succeeds. Before the mark that save waits, so the warning lasts until the mark.
- The meter is not configuration: `records_readable` (A14) excludes `Energy`, so an unreadable meter never blocks the mark of a new image (safety review S1).
- After a collection fault, an older save can come back under the latch (A6). The total then goes back to it, with `storage_read_only` shown. This is the exception to "never decreases", written in the spec.

### D5. Saving (answers B2, S7, S8, S13)
- One pending energy job at most. A periodic job is replaced by the latest values. A reset or import job is never replaced: a periodic save waits behind it and is then built from the applied meter.
- Writer order: Off, then every other job, then energy. A store in flight is not pre-empted; A11 bounds the Off. An L2 test checks an Off behind a collecting energy store (task 6.5).
- `next_op` checks the energy job in its own branch after every other job, not appended after the user-write tail (A15).
- Triggers:
  - periodic: dirty, and ≥ 300000 ms since the last **attempt** (S8). Only an attempt to store the values counts: a reset or import store does not restart the spacing, so a periodic save may follow the apply at once;
  - session close: at once, but at most once per 60000 ms after the last attempt; a sooner close stays dirty for the next allowed save (pre-archive safety review: a flapping pilot would otherwise store every few seconds, about 100–200 erases a day);
  - before a restart: `restart.rs` gains condition (5), "one energy store attempt has ended since the request, when the meter is dirty". It is skipped before the mark, on read-only storage and during a factory reset. It shares the 2000 ms bound and, for an unattended restart, does not extend the 60 s bound beyond one attempt.
- Factory reset: from `factory_reset()` on, `observe_energy` is ignored (like `observe_settings`, A9). A queued periodic job is dropped. A queued reset or import job ends with a refused completion, like the other jobs a reset drops (m1-config D8). An energy store in flight is not rescheduled by `done()`. The reset's restart does not flush.
- `reports` holds one completion per record kind with jobs (A13, `manager.rs:397`); it grows by one for energy.
- `flush_energy(now_ms)` only makes the energy job due, ignoring the 300 s spacing, when the meter is dirty; `next_op` order still applies. `restart.rs` calls it only when at least 1400 ms of its bound remain, no user write is pending or due, and the last store of this boot took at most 700 ms (the `config` task records each store's duration). Otherwise it skips condition (5). A slow store means degraded storage (A11: a collecting store took 3.3 s at rest), where an Off queued behind the flush could be cut by the restart. Skipping costs at most 5 min of energy, which is accepted (safety re-check S2). `energy_attempt_ended_since(t_req)` reports whether one attempt both started and ended at or after `t_req`, as `restart.rs` requires for its other conditions. `restart.rs` condition (5) uses both.

### D6. Wear, and why `nvs` rather than the FS partition (answers S14)
Measured by `tools/nova-nvs/tests/wear.rs` `scenario_wear_of_energy_stores_is_measured` (task 2.8, L1): a 32-byte energy record (every counter near its maximum, the largest `EnergyV1`) stored through the config codec on the 5-sector `nvs` partition, one per 300 s of charging, with the user automation of m1-config D6 (a user store with a temporary limit every 30 s, ten per energy store). Erases per store, garbage collection included: **0.0101** for the mix (2,219 erases in 220,000 stores), **0.0118** for the energy record alone (711 in 60,000), 0.0079 with two user stores per energy store. Each store erases at most one sector. This is slightly above the 0.01 that m1-config D6 measured for user records alone: the energy record is larger than the median user record, so fewer items fit per page. The table uses the measured figures; lifetime is 5 sectors × 100,000 cycles.

| Case | Energy writes/day | Sector erases/day | Lifetime |
|---|---|---|---|
| Typical: 3 h of charging, 1 session | 37 | 0.44 (0.0118 each) | over 3,000 years |
| 24 h of charging | 289 | 3.4 | about 400 years |
| 24 h of charging + worst user automation (m1-config D6) | 289 + 2880 | 32.0 (0.0101 each) | about **43 years** (48 before) |
| 24 h of charging + hostile mode toggling | 289 + 17280 | 177.4 | about **7.7 years** of continuous attack (8 before) |

- Collections become more frequent: in typical use the store count rises by about 8×. Each store still erases at most one sector, and the Off bound holds behind it (A11, task 6.5). The worst store takes 21 write and erase calls (energy record alone) or 18 (mix), within the six-key pin of the harness.
- The FS partition has no record layer yet. It would need a new atomic store, CRC and wear harness for a single 33-byte record. `nvs` already has all three, measured. Moving the record later (history in the FS) is open, but not needed for 37 writes a day.

### D7. Reset and import (answers B3)
- Both are installer jobs with a ticket and a completion. The manager applies them on completion, on core 0 (D1).
- **Import:**
  1. allowed only while `importable` is true;
  2. the API asks the link for one `$GU` read (D8) and compares it with the confirmed `controller_total_wh`;
  3. it stages `total = read × phases + session_mwh`, with `importable = false`. The controller's total does not yet include the open session (A10), so this is exact;
  4. on completion, the meter sets the total to the staged value plus the energy counted since staging.
- **Reset:** stages zeros with `importable = true`, keeping `session_open`. On completion, the meter zeroes, again plus the energy counted since staging.
- The import uses the stored installer `phases`.
- An import is refused with 409 `session_changing` while `settled` is false or `presence` disagrees with `session_open`. The controller adds its session to `$GU` as soon as it sees the unplug (`EnergyMeter.cpp:30-35`), before Nova has any reading of it. So after the `$GU` answer the import waits, within the same 5000 ms bound, for core 0's meter to observe a snapshot holding a status reading (`$GS` or `$AT`) observed after that answer. Only then does it check, on core 0, against the meter's own last snapshot, so `plug_ins` has already been applied. Invariant: a status reading taken before the `$GU` answer never passes the import check.
- The handler waits at most 5000 ms for the completion. Past that it answers 504 `save_pending`, and the job continues; the state shows the result. The completion reaches the handler through an `ENERGY_RESULT` signal in `deliver()` (`config_task.rs:111-145`), like `SYSTEM_RESULT`.
- Refusals:
  - before the mark: 409 `image_not_confirmed`;
  - a reset or import already pending: 503 `busy`;
  - read-only storage: 503 `storage_error`.
- A client that disconnects after staging does not cancel the job; its completion is reported once.

### D8. `$GU` on request (`rapi`)
- Remove `Poll::Energy` and the snapshot's `energy`.
- Add a one-slot `Link::request_energy_read()`, picked in the synced poll tier, after control, heartbeat, boot-lock and `$FF` commands and before `console_pick` (`crates/rapi/src/link/mod.rs:757-798`), never in the unsynced `pick`. A retry goes back through `pick`, never back to back. Its worst delay to a control frame is one reply timeout, as for today's `$GU` poll. The answer is `Ok(total_wh)` or `Err(LinkNotReady | Failed)`.
- The firmware routes it like the console path (`console_path.rs`), with its own slot. A second request while the slot is taken gets `busy`. The HTTP handler waits at most 5000 ms (two RAPI tries).
- After an `Ok` answer, core 1 stamps it, then asks the link for a status reading "soon" (`Link::request_status_soon`). That `$GS` is picked after control, heartbeat, boot-lock, `$FF` and due polls, so it adds no delay to a control frame beyond the one reply timeout above. It gives the import a status reading strictly later than the answer without waiting for the 5000 ms `$GS` poll (group 5 review). A later `$GS` or `$AT` makes it needless.

### D9. Phase count in the installer record (v2)
- `InstallerV2 { max_current_ma, phases: u8 }`. v1 decodes as `phases = 1`.
- The installer write version depends on the job: v2 when the gate allows it; otherwise v1 when `phases = 1` (v1 is in `ROLLBACK_SAFE`, so this also covers creation at commissioning). Today `next_op` picks the version before it looks at the job (`manager.rs:980`, `formats.rs:112-113`), so this is a change in `config`. A single-phase PUT before the mark is stored in v1 and therefore reads as defaulted again after a reboot; the UI's re-prompt is expected and errs on the safe side.
- `ROLLBACK_SAFE` deliberately stays unchanged. The module doc at `formats.rs:13-15`, which says a new kind must update it, is reworded: no downgrade below this change is supported, and new kinds and versions simply wait for the mark.
- No downgrade is supported (owner). An image that cannot read the stored records never marks itself and rolls back at its next restart (m1-ota D7), so nothing more is done.
- A PUT with `phases = 3` while the gate would not write v2 now (before the mark, with a v1, absent or unreadable record) is refused with 409 `image_not_confirmed` and never queued. The check runs in `stage_installer`, under the manager lock. A queued v2 job would hold back an installer decrease in the same PUT for at least 30 s, or for the whole run if the mark is denied, and every later PUT would get `busy` (safety review B1).
- `phases` is always persist-then-apply. It is never part of the unsaved-decrease exception: an unsaved decrease applies the new maximum with the stored phase count.
- **Provenance.** A phase count read from a v1 record is *defaulted*; only a PUT writes an explicit one (v2). `GET installer/limits` reports `phases_defaulted`, and the UI asks the installer to confirm. `phases_defaulted` covers both a v1 record and an unreadable one (an unknown count); only an absent record (a fresh unit) reads false. **Constraint on the later power-limit change:** a defaulted or unknown phase count counts as 3 for any power limit, which errs toward the lower current (safety review S3).
- `set_installer(max_ma, phases)` replaces `set_installer_max`. `phases` changes no cap. The debounced `presence` (D3) is for the meter only and replaces `vehicle_connected` nowhere in control or resume logic.

### D10. API and UI
- State:
  - `energy { session_wh, session_charge_time_s, session_open, total_wh }`, from core 0's meter at serve time;
  - `measurements.power_w`, from core 1's snapshot.
- `installer/limits` requires `phases`. New routes: `installer/energy` (GET), `installer/energy/import` and `installer/energy/reset`.
- `api/openapi.yaml` is updated; `api_version` is unchanged.
- UI: the voltage field is labelled "voltage per phase (line to neutral in three-phase)" (S11).

## Failure modes, by step

| Step | Error | Power cut | Restart | Concurrent request | Client gone | Stale or reordered input |
|---|---|---|---|---|---|---|
| Integrate (core 1) | Bad `$GG` (negative or > 80 A): no energy | RAM counters lost; ≤ 300 s of energy since the last save lost. If power cuts reboot Nova more often than every 300 s during a charge, no periodic save happens at all; restarts Nova initiates still flush | Counters restart at 0, and core 0 takes its baseline from the first snapshot | n/a | n/a | Link not up or status stale: no step; gap > 3 s capped |
| Observe (core 0) | Implausible delta: discarded, new baseline, logged | as above | Baseline is zero, the same boot as core 1 | A missed snapshot is covered by the next delta | n/a | A snapshot not later than the previous one is ignored |
| Periodic store | Failed: kept dirty, retried ≥ 300 s after the attempt | Old or new record (atomic) | Flush: one attempt within the restart bound | Off goes first; a reset or import job is never replaced | n/a | Built from the meter at write time |
| Session close store | as above | Session reopens if the restore sees a vehicle; otherwise closes again after two readings | as above | as above | n/a | Debounced presence from synced, post-resync readings; boot readings ignored |
| Reset or import store | `storage_error`, meter unchanged; 504 `save_pending` past 5000 ms | Old record (atomic); the API answer was not sent or was an error | Same | `busy` | Job completes; result dropped | Import: `$GU` checked against the confirmed value (409 `controller_total_changed`), and the session settled (409 `session_changing`) |
| Installer `phases` write | Store fails: refused (no change) or, for a decrease, unsaved with the stored phases; a retry keeps the provenance | Old or new record (atomic); a v1 record reads as 1 phase, defaulted | Read back from the record; defaulted if v1 or unreadable | `busy` while one is staged; three-phase refused before the mark, never queued | Job completes; result dropped | n/a: the PUT carries the value |
| Restart flush | Store fails: restart proceeds (≤ 5 min lost) | Same as a periodic store | n/a | Skipped when a user write is pending or due, < 1400 ms of the bound remain, or the last store took > 700 ms; `next_op` order keeps Off first | n/a | n/a |
| Factory reset | Energy erase retried like the other steps | Erase order: Off, then energy; a cut leaves an old total, harmless | No flush | Periodic job dropped; reset or import job ends refused; a store in flight is not rescheduled | n/a | n/a |
| `$GU` read | `link_not_ready` or `busy`; GET shows null | n/a | Slot lost; the request fails | `busy` | Slot freed when answered | Value compared at import |

## Risks / Trade-offs
- [A spurious "not connected" after a controller boot (A12)] → boot readings ignored and two-reading unplug (D3); L2 6.3 and L3 8.3 check it on the simulator and on the real 8.2 controller.
- [Nominal voltage differs ±10 % from the real one; CT accuracy] → same as upstream; external voltage comes later in M2.
- [About 8× more collections in typical use] → each store erases at most one sector; the Off bound is tested behind an energy store (6.5).
- [A collection fault brings back an older total] → accepted exception, shown as `storage_read_only` (D4).

## Migration Plan
- Bench units keep their installer v1 record (single-phase). The meter starts at 0, importable, with no warning.
- `nova-nvs provision` gains `--phases`. The L2 scenarios and `tests/l2/test_web_ui_api.py` read `energy.*`.
- A downgrade is not supported (owner, 2026-12-18).
