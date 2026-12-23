# Design: m2-measurements-page

Safety-relevant (the measurements feed load shedding): `safety-reviewer` gates this design (task 0.2) and the diff.

## Context

Six measurement topics sit in the MQTT page, the MQTT resource and the `mqtt` record. The owner wants them on a page of their own, which must later accept two more measurements (`m2-solar-divert`) and a second source (HTTP, M3). See proposal.md.

Crates: `config`, `api` (domain, host-tested), `firmware/esp32` (glue), `web-ui`.

## Assumptions

Read 2026-12-23 unless noted. Paths are relative to the repository; `config` stands for `crates/config`.

| # | Fact | Evidence |
|---|---|---|
| A1 | The `mqtt` record is at version 3: v1 + `use_retained` + the power limit topic. v1 and v2 are read, never written. Largest: 550 B | `config/src/dto.rs:98-131`, `record.rs:41-43`; goldens of the largest v1, v2 and v3 records in `config/tests/mqtt.rs:85-140` |
| A2 | Its fixed part is 17 B (envelope 6, enabled 1, port 3, protocol 1, option 1, five length bytes), its connection texts at most 215 B (64 + 23 + 32 + 64 + 32), each topic 1 + 52 B: 17 + 215 + 6 x 53 = 550 | `config/src/dto.rs:101-131`, `record.rs:49-50`; computed, agrees with A1 |
| A3 | A record is at most 560 B. One page must hold every kind at that size: 7 x (8 + 568) = 4,032 of 4,088 B, asserted. With 8 kinds: 4,608 B | `config/src/record.rs:25`; `crates/nvs-map/src/map.rs:195-216` |
| A4 | A record longer than an image's own limit does not fit its read buffer. That image takes the whole map as corrupted: read-only, every record unreadable, installer maximum 0 mA, mode Off | `sequential-storage` 8.0.2 `item.rs:139` (`BufferTooSmall`), `nvs-map/src/map.rs:622`, `:984-1006`; `firmware/esp32/src/storage.rs:81-88`; seen at 512 B in `m2-load-shedding` probe 0.5 [L1] |
| A5 | An older image that meets an unknown **kind** ignores it on an intact page. It latches read-only only if a power cut interrupted a page collection, or if such an item is damaged. So "latches on an unknown kind" is true in those two cases only | `nvs-map/src/map/check.rs:432-450`, `:732-735`; `m2-mqtt-client` design A8, A10 [L1] |
| A6 | An older image that meets a newer **version** reads that one record as unreadable, nothing else | `config/src/record.rs:576-580` |
| A7 | `check::Keys` is a `u8` with one bit per kind number, 1 to 7: an eighth kind needs a wider type, a new map code and the damage proofs again | `nvs-map/src/map/check.rs:56-80`; `map.rs:218-236` |
| A8 | Raising the record limit by 48 B cost 432 B of statics. The classic main-stack margin is 1,088 B for a floor of 1,000 B, so 88 B are free | `m2-load-shedding` D9, D12 [L1]; `m2-pause-across-restart` design, "Budgets" [L1] |
| A9 | The manager holds one MQTT job. A second one is refused as busy until the first is stored or failed; the settings in force change only when the store ends | `config/src/manager.rs:1310-1323`, `:1522-1529` |
| A10 | Staging runs in the task that owns the manager and already merges the kept password and power limit topic from the settings in force | `crates/api/src/mqtt/resource.rs:119-156` |
| A11 | `MqttStored` clears every reading and bumps the revision in one critical section, then wakes the session, whatever changed. It runs in the `config` task, so a client that left changes nothing | `firmware/esp32/src/mqtt.rs:186-196` |
| A12 | The router checks the fields of the request first: 400, then 422. The manager then checks the whole record at staging, before anything is queued: 503, 409, then 422 for a rule that needs the stored part (kept password, base topic) | `crates/api/src/route.rs:612-641`; `config/src/manager.rs:1310-1323`; `record.rs:890-892` |
| A13 | PUTs of installer resources take one lock, without waiting: 503 when held | `firmware/esp32/src/installer_path.rs:85`, `:201`, `:232` |
| A14 | Topics, quantities and subscriptions are paired by position, `topics()` with `Quantity::ALL` | `config/src/record.rs:193-204`; `firmware/esp32/src/mqtt.rs:619` |
| A15 | A PUT body with an unknown field is a 400 | `crates/api/src/dto.rs:265-267` |
| A16 | The measured voltage, else the installer's, has **two uses**: the energy count, and turning the power headroom into amps. Limit 9000 W, house at 3000 W without the car, one phase: 26 A at 230 V, 50 A with a topic that sends 120 V | `openspec/specs/energy-meter/spec.md` "Energy uses the voltage in force at each reading"; `openspec/specs/load-shedding/spec.md:106`; `crates/evse-core/src/shedding/shedder.rs:452-465`; figures: safety review, 2026-12-23 [L1] |
| A17 | UI today: 99,085 B of 102,400 B, gzip | `node web-ui/scripts/size.mjs`, 2026-12-23 [L1] |
| A18 | UI with this page: **100,332 B, +1,247 B**, 2,068 B left | Throwaway build of the page described in D4, texts in both languages, 2026-12-23 [L1]; deleted |
| A19 | Image `release esp32`: 1,242,960 B, 129,904 B under the gate | `m2-pause-across-restart` design, "Budgets" [L1] |
| A20 | No new static is needed: same job, same completion, same result signal, same reply buffer | A9, A11, A13; **figure unverified**, measured in task 2.4. No decision rests on it |
| A21 | `shedding.inputs` in the state lists the needed inputs with their status, but **none at all** when every needed one is missing (`no_source`): no topic stored, or MQTT off | `crates/evse-core/src/shedding/shedder.rs:429-450`; `crates/api/src/state.rs:224-250` |
| A22 | The Load shedding page decides "needs a topic" from the typed limits, and a page change drops the form | `web-ui/src/SheddingEditor.svelte:36-44`; `web-ui/src/App.svelte:154-176` |
| A23 | The first successful save ends `mqtt_config_unreadable`, whichever part it stores | `config/src/manager.rs:1522-1525` |
| A24 | A retained message that is not accepted leaves no reading, only a count in the MQTT status | `crates/api/src/mqtt/dispatch.rs:13-18`, `:40-42` |
| A25 | A retained **power limit** is accepted even with "Use retained values" off. It is dropped only when a live one already arrived in the same session, which is newer | `crates/api/src/mqtt/dispatch.rs`, `dispatch()`: `rx.use_retained \|\| quantity == Quantity::GridPowerLimit` |
| A26 | A new revision forgets the received power limit; the configured one then applies alone. It is never a needed input, so nothing reports it missing | `crates/evse-core/src/shedding/inputs.rs:229-275`; `shedder.rs:429-450`, `:465` |
| A27 | The cap in force and the published cap differ: retained readings lower only the published one. A new revision drops them. The main spec protects the cap in force | `shedder.rs:226-271`, `:383-394`; `openspec/specs/load-shedding/spec.md:219` |

## Goals / Non-Goals

**Goals:** one page and one resource per concern; no topic lost or swapped; no change of what a stored topic does.

**Non-Goals:** a second source, or a field that prepares it; new measurements; a narrower reset on save; a change of the record format.

## Decisions

### D1. The topics stay in the `mqtt` record

The page and the resource do not need a record of their own. The record is read and written by one manager, so a resource can own part of it, as limits and load shedding already share the installer record.

| Option | Largest record | Page bound (4,088 B) | Cost and risk |
|---|---|---|---|
| **1. Keep the record** (chosen) | 550 B, unchanged | 4,032 B, unchanged | Nothing to migrate, no storage code, older images read everything. A damaged record loses broker and topics together, as today |
| 2. New kind "measurements", limits per kind | 325 B now, 431 B with eight topics; `mqtt` falls to 231 B | Sum of the real maxima, about 1,500 B | Changes the most tested crate (A7). Two records to migrate, and the rollback cases of A5. Gains nothing while MQTT is the only source: topics without a broker are useless |
| 3. Raise the limit for `mqtt` to 656 B | 656 B with eight topics | About 1,450 B with limits per kind | About 860 B of statics by the ratio of A8, for 88 B free. An older image that meets a record over 560 B loses **every** record (A4) |
| 4. Shorter topics, 40 B | 560 B with eight topics | Unchanged | Refuses topics stored today, up to 52 B |

**Room for `m2-solar-divert`** (two topics of 52 B, `battery_power` and `solar_power`): `mqtt` v4 = v3 + the two topics, written as v4 only when one of them is set, so a unit that does not use them can still go back (A6). The record stays at 560 B at most, for the settings together:

- eight topics of 52 B always fit when host, client id, user, password and base topic take 119 B or less of their 215 B. Example: a 19-character host, an 11-character client id, a 10-character user, a 30-character password and an 11-character base topic take 81 B;
- with every connection text at its longest, eight topics share 320 B, 40 B each.

Past that, the store is refused by the check that exists (A12); `m2-solar-divert` gives it a clear message. Its own settings (7 B) go in the installer record, which needs no room here.

An eighth kind will need limits per kind one day. The change that needs it does that work; if the topics move then, neither the page nor the resource changes.

### D2. Two parts, merged where the record is owned

`MqttSettings` holds its measurement part as one value (six topics and `use_retained`). Each resource stages its own part, and the other is copied whole from the settings in force, in the task that owns the manager (A10). No field-by-field copy, so nothing can be swapped or forgotten there. Same job, same completion, same apply.

The one rule that spans both parts is "no topic under the base topic". On a measurements PUT the refused field is the topic. On an MQTT PUT the stored topics are valid among themselves, so a refused topic can only mean the new base topic: the error names `base_topic`, the field on that page.

The record's types and bytes do not change; the encoder and decoder map to the new value.

### D3. API

| | `installer/mqtt` | `installer/measurements` (new) |
|---|---|---|
| Settings | enabled, host, port, protocol, client id, user, password, base topic | `grid_power_topic`, `grid_current_l1_topic`, `_l2_`, `_l3_`, `grid_voltage_topic`, `grid_power_limit_topic`, `use_retained` |
| Status | state, last error, connected time, dropped counts | `mqtt_state`, `readings` |

- Field names, bounds and errors are those of today. `grid_power_limit_topic` absent keeps the stored topic, `use_retained` absent is false: a move, not a new rule.
- **Second source later:** a flat, optional `grid_power_source` beside `grid_power_topic`, absent meaning MQTT. Additive, and the row gets one more control. Nothing is built for it.
- `use_retained` goes with the measurements: it says which values Nova accepts, not how it connects.
- `mqtt_state` is repeated so the page explains missing values with one request every 5 s.
- A topic sent to `installer/mqtt` is a 400 (A15), so an old client learns that its topics were not stored.
- **"Used by" is computed by the page**, from the stored load shedding settings and the phase count, with the function that the Load shedding page uses, so they cannot disagree. Rejected: taking it from `shedding.inputs`. That list is empty in `no_source` (A21), exactly when a first limit is set and the rows must be found.
- **"Too old" comes from `shedding.inputs`** (status `stale`), already in the page's state stream. An input can only be stale once a source exists, so A21 does not matter, and the page needs no delay comparison of its own.

### D4. The page

`#measurements`, "Measurements" / "Mesures", between MQTT and Load shedding. Group "Grid" / "Réseau"; the solar rows add to the same list.

```
Grid power        The house takes 1,240 W from the grid · 0:04 ago
  Used by Load shedding
  Needed for a power limit. In watts: positive when ...
  MQTT topic [maison/energie/puissance]
Voltage           232 V · 0:40 ago
  Optional. The voltage of one phase at the charger: 230 V in Europe, ...
  MQTT topic [maison/energie/tension]
▸ Other measurements (currents, power limit received)
[ ] Use retained values
[Save]
```

- **Shown:** grid power, voltage, what a set limit needs, and any stored topic. A stored topic is therefore never hidden. **Folded:** the rest. L2 and L3 do not exist on a single-phase unit unless stored (as today). Rows are placed from the stored documents, never from what is typed, so nothing moves while typing.
- **Sign:** "The house takes 1,240 W from the grid" / "La maison consomme 1 240 W du réseau"; "The house sends 800 W to the grid" / "La maison renvoie 800 W vers le réseau". Never a minus sign. The hint says how to correct a wrong direction, and that a value about 1000 times too small means the meter sends kW: 1.24 sent for 1.24 kW reads as 1 W, and shedding never acts.
- **When it is needed** is always written in the row, load shedding on or off. The mark "Used by Load shedding" comes on top while a stored limit needs it.
- **Names:** the last row is "Power limit received" / "Limite de puissance reçue", so nobody types 9000 in it.
- **Voltage:** the row says that it is the voltage of one phase at the charger and that the power limit of Load shedding uses it too (A16). No plausibility check is added: the live value is on the row.
- **Power limit received:** the row says to send it retained, and that the limit of Load shedding applies until a value arrives (A26). The advice holds with "Use retained values" off (A25).
- **Nothing arrived:** with MQTT connected, the row points to the ignored messages of the MQTT page. A source that only sends retained messages shows there and nowhere else (A24).
- **Unsaved edits:** the links between the three pages become "Save first" while a form holds an edit (A22). Otherwise the limit just typed is lost, and the page it leads to does not know it. Rejected: keeping drafts across pages (state to own and to expire, for a link).
- **After a damaged record** the first save ends the warning although the other part is empty (A23), and the device cannot know which topics existed. So the web app keeps two marks in memory, "connection lost" and "measurements lost":
  - both are set when the warning becomes active, or is active in the first state received. Not on every state: one sent just before the save took effect would set them again;
  - each ends when a save of its own page is confirmed. An uncertain answer ends nothing, so the notice stays;
  - while "measurements lost" is set, Measurements shows the notice, which names "Power limit received", and unfolds **every** row. While "connection lost" is set, MQTT shows it. A save links to the other page while its mark is set.
- **After a reload** the marks are gone. The MQTT page therefore reads `installer/measurements` once when it opens, and says that no measurement is set up, naming "Power limit received", when all topics are empty. If that read fails it says nothing about them.
- Rejected: a warning per part (a new state in `config`, for a rare event).
- **"Nova reconnects"** is said only when MQTT is on.
- **Too old**, and **refused** (status `error` with a value, for example a meter in mA), appear only where load shedding uses the value (D3). The voltage never expires (`grid-measurement`), so it shows its age alone.
- Polling as on the MQTT page: one read at the opening, then every 5 s while visible. The load shedding settings and the limits are read once.
- One save for all rows. A save per row would reset the readings once per topic, and could not swap two topics (they must differ).

### D5. A save still drops every reading

On both pages: the revision changes, every reading is cleared, the session reconnects, and with load shedding on the fallback applies until two new readings (A11). Both pages show the warning, `mqtt.shedding_save_warning`. It says that this can take more than a minute (two readings of a meter that sends every 30 s, plus the reconnection), and that the pause has no end if the save removes a needed topic or turns MQTT off.

**The received power limit is forgotten too** (A26). With 4000 W received live and 9000 W configured, the cap can go from 4.3 A to 26 A after two new power readings, until the limit is sent again. Sent retained, it comes back with the subscription, normally before the second power reading. The row and the guide say so. This is today's behaviour on every MQTT save and every restart.

Rejected: dropping only the readings whose topic changed. It would need a revision per measurement and a change of subscription inside a live session, on the path that proves readings fresh, to save a pause of a minute or two on a rare action.

### D6. Budgets

| Item | Today | This change |
|---|---|---|
| UI, gzip | 99,085 B of 102,400 B (zlib) | **101,446 B** with `size.mjs` (zlib), under the bound of 101,500 B set for this change. The build gate packs with zopfli: **97,349 B** of 102,400 B, so about 5 KB is free |
| Image | 129,904 B under the gate | `release esp32` 1,243,504 to **1,250,688 B** with the final UI, +7,184 B. On the merged tree, with the Charge page fix of `main`: 1,250,944 B, 121,920 B under the gate |
| Statics, main-stack margin | 88 B over the floor | Margin 1,072 to 1,040 B, floor 1,000 B: 32 B of `.data`, attributed to one more copy of the state name table (2.4) |
| Heap | One reply buffer of 2,688 B per request | Unchanged: the widest measurements document is smaller than today's MQTT document |
| Flash writes | One per save | Unchanged |

`m2-solar-divert` estimates 5 to 6 KB of UI. With about 1,000 B left it needs its budget increase in any case; 110,592 B is still enough.

## Invariants (each has a test task)

- INV1. A store of one part leaves every byte of the other part unchanged (1.2).
- INV2. The topic sent for a measurement is the topic stored, subscribed and shown for that measurement, for six distinct topics (1.2, 2.2, 4.1).
- INV3. The bytes written for given settings are those the previous image writes (1.1).
- INV4. After the 200 of either PUT, no reading received before it is reported or used, and the **cap in force** has not risen (2.2, 4.2).
  - The **published** cap can rise when "Use retained values" is on with fallback `min` (A27). Example: limit 9000 W, retained grid power 12,000 W: 0 A before the save, 6 A after it, so a paused car can start. The retained value is gone, and 6 A is the fallback the installer chose. With `stop` it stays 0 A. Existing behaviour on every MQTT save, not changed here.
- INV5. A stored topic is always visible without opening the fold, and so is every row while the measurements are marked as lost (3.2).

## Failure modes, by step

S1 validate and stage; S2 write the record; S3 apply (clear the readings, reconnect); S4 first start after the update; S5 return to the previous image.

| Step | Error | Power cut or restart | Concurrent request | Client gone | Stale input or older image |
|---|---|---|---|---|---|
| S1 | 422 or 400: nothing staged, the old topics feed load shedding | Nothing stored | The other PUT holds the lock or the job: 503, nothing staged. After it ends, the merge takes its result, so neither part is lost | Staged: the store completes | Form older than the stored settings: overwrites its own part only, last save wins, as today |
| S2 | Refused, 503 storage error: settings, readings and session unchanged | Old or new record, both parts together (one item write) | As S1 | The store completes and applies | Factory reset meanwhile: the store is not applied, then erased, as today |
| S3 | Broker not reached: readings empty, fallback, page says "not connected" | Readings are RAM: fallback until two new readings; then the configured power limit alone until the received one is sent again (D5) | A read sees the new topics with empty readings | Applied by the `config` task, not the client. The page keeps its "lost" notice, since the answer is unknown | A message of the old session finds another revision and is dropped |
| S4 | Damaged record: MQTT off, no topic, warning; load shedding falls back (stop or 6 A), as today | No write happens at S4, so there is nothing to interrupt | n/a | n/a | v1, v2 and v3 read as today |
| S5 | n/a | No write | n/a | n/a | Same record version: the older image reads everything. Before the mark a PUT is refused with 409, as today |

**After a damaged record**, saving either page stores that part and defaults for the other, and ends the warning. What load shedding then does depends on the topic:

- a **needed** topic (grid power, a current) not typed again: fallback, and Load shedding says which measurement is missing;
- the **received power limit** not typed again: nothing reports it, and load shedding runs at the configured limit. Example: 9000 W instead of 4000 W. Never above the installer's own limit, but above the one the owner expects. Only the notice, the unfolded rows and the sentence of the MQTT page tell (D4);
- the **voltage** not typed again: the installer's voltage applies.

Remaining gap, accepted: the warning ends, the page is reloaded, and at least one topic is stored. Nothing can then tell a lost topic from one never set.

## Risks / Trade-offs

- **R1. Long texts together** (D1): eight topics near 52 characters with a very long password and host can be refused after `m2-solar-divert`. Rare, stated, nothing lost.
- **R2. UI budget:** about 1,000 B left, and 90 B under this change's own bound. The next change must raise it.
- **R3. Two places to set up MQTT.** Each page links to the other, and the guide gives one order: MQTT, Measurements, Load shedding. Load shedding saved first pauses the charge or drops it to 6 A until its values arrive; "Save first" on that page says so.
- **R4. L2 tests** set broker and topics in one PUT today. Two PUTs mean two reconnects: the helper waits for the second session.

## Migration Plan

None for a unit. API v1 is unpublished: `api_version` stays. `m2-solar-divert` rebases its D8, its task 4.1 and its web-ui delta "Settings are split into sections" on this change.
