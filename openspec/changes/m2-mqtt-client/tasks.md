# Tasks

## 0. Probes and review gates

- [x] 0.1 Done 2026-12-19 (throwaway branch, logs and sources in `~/.cache/nova-mqtt-probe-logs/`): `release esp32` +84,384 B `rust-mqtt`, +28,896 B `minimq`, +8,416 B in-house; F2 60,636 / 59,316 / 60,984 B against a need of 62,797 B, every upload row 503 `busy`; retained flag delivered by all three; will after 48 s; statics delta not recorded (moved to 5.1). Folded into A16, A18, A19, A27–A29, D1, D2 and D5; owner chose `minimq` and rule 3 [L1 size, L2 heap]. Probe the client cost (D1, D2). Agent: `esp-firmware-dev`; `senior-dev` if the heap does not fit. Work on a throwaway branch and never merge it.
  - **Session:** a minimal MQTT session in `firmware/esp32`: connect with a last will, subscribe to 4 topics, publish 6 topics every 5 s, receive 4 topics at 1 Hz. The broker is Mosquitto on the L2 host, at 10.0.2.1.
  - **Candidates:** first `rust-mqtt` =0.6.0; then `minimq` =0.13.6, after checking in its source whether a received publish exposes the retain flag and how the will is attached.
  - **Record for each candidate:**
    - the `release esp32` image and its delta against main;
    - the statics delta (`nm -S` on the esp32 ELF);
    - at L2 on esp32s3 `test`, with the `test_stream_heap.py` method: free and `min_free` idle and with 2 streams, MQTT off then connected; the held heap `M_conn`; the peak during a 200 msg/s burst; and the row "2 streams + MQTT connected + upload".
  - **Verify:**
    - the figures are written into design A18/A19 and D2;
    - the decision rule of D2 is applied and the outcome recorded in D2: proceed, `m2-ap-heap-on-demand` first, or yield to an upload;
    - the library choice is recorded in D1 [L1 size, L2 heap]
- [x] 0.2 Not needed (owner, 2026-12-19): 0.1 landed on D2 rule 2, but the owner chose rule 3, the upload yield (D2 outcome, D5, Q4), so `m2-ap-heap-on-demand` is not a prerequisite. Gate the prerequisite. Only if 0.1 lands on D2 rule 2:
  - implement, review and merge `m2-ap-heap-on-demand` first;
  - repeat the 0.1 heap row on its merge.
  - Verify: the row "2 streams + MQTT connected + upload" is admitted, and the figure is recorded in D2 [L2]
- [x] 0.3 Not needed (owner answered Q1 "IP or DNS name", 2026-12-19). Probe `.local` resolution. Only if the owner answers Q1 "only `homeassistant.local`". Agent: `esp-firmware-dev`.
  - Enable embassy-net's `mdns` feature.
  - Check that a `.local` query and `edge-mdns` on port 5353 coexist.
  - Measure the flash delta.
  - Verify: the result is recorded in A24; the host validation of D7 accepts `.local` only if the probe passes [L1 size; L3 resolution, owner]
- [x] 0.4 Desk check and tests of the two-of-eight key codes (A8). Agent: `senior-dev`. Done 2026-12-19: every damage rule holds for 0x11 beside the six codes (the rules depend on the codes only; `suspects` now runs on a code table, `named_codes`); seven exhaustive tests in `crates/nvs-map/src/map/check.rs` (a bad 7th code, 0x01, 0x07 or 0x13, fails six of them); module doc and `map_code` doc updated. 0x11 stays [L1].
  - Re-prove each damage rule of the `nvs-map` module doc for code 0x11 beside the six existing codes.
  - Write L1 tests that flip one bit and set bits in both key bytes of a key-7 item, beside every other key.
  - Verify: the module doc is updated and the tests pass; if a rule fails, the design picks another code [L1]
- [x] 0.5 (owner report 2026-12-19, recorded in A25) Owner probe of the meter (A25, R4; owner only, informs `m2-meter-input`, does not block this change).
  - Watch the ZLinky's attributes on the broker for 10 minutes, with `mosquitto_sub -v -t 'zigbee2mqtt/#'` or HA's MQTT view.
  - Note which values change and how often: `apparent_power`, `rms_current` (and `_ph_b`, `_ph_c`), `rms_voltage`.
  - Verify: the report is recorded under A25 [L3]
- [x] 0.6 Done 2026-12-19 (fresh `architect`): yield moved after admit + PIN with the heap check left to `Block::take()`, a resume token riding with the admitted `Upload`, flag check and allocation in one synchronous step (I9, new I11; the old "yield before admission" let any request, or a second upload, end or resume MQTT during an update); abort needs `flush()` before drop or no RST is sent (A28); write bound 5000 ms on publish/subscribe; 5 topics broke the 512 B record, bound 52 B (D7, Q5); oversized split by protocol (MQTT 5 withholds); 3.1.1 return codes, RAP defaults, `TcpSocket` read cancel safety verified in source (A19); classic heap margin (A3, A30); change cap enforced through `NOVA_SIZE_GATE` (R7); M3 discovery size (D9); tasks 5.7 fuzz, 6.4/6.5/9.2 extended. Design review by a fresh `architect`, after 0.1–0.4. Check coherence with `m2-meter-input` and with M3's MQTT, the heap and flash feasibility against the measured figures, and the missing cases. Verify: findings folded into the design, specs and tasks
- [x] 0.7 Done 2026-12-19 (`safety-reviewer`): gate passed with conditions, F1–F9 folded: F1 yield ends only with the token dropped and no `Block`/`Update` (live count, I9, Resume row); F2 the upload waits on held bytes 0, never on `yielded` ("Upload with MQTT disabled"); F3 rev bump and cell clear in one `CS` in every state, stale-rev writes dropped (I3, "Settings stored during an upload"); F4 6.9 with MQTT and 2 streams, 3-stream figure, owner decides if it fails (A12, R6); F5 every `poll()` return counts toward 8 (D6, 6.8 unthrottled); F6 fallible session allocations, `size_of` sum (D5); F7 `MqttRefused` on reset (D7, 2.5); F8 socket owned outside the session future (D3); F9 receive time is not freshness (follow-up, 5.8). Safety review of the design by `safety-reviewer`:
  - the Off bound with a seventh key;
  - the core-0 flood bound (D6);
  - the heap floor (D5) and the upload yield: its place after the PIN, the resume token riding with the admitted `Upload`, the flag and allocation in one synchronous step (I9, I10, I11);
  - the factory reset order;
  - invariants I1–I11 as the input of future current limits, and the measurement gap during an upload.
  Verify: findings folded, gate passed

## 1. `evse-core`: measurement hand-off types

- [x] 1.1 Done 2026-12-19 [L1]: `crates/evse-core/src/measurement.rs`, no_std, no floats, module doc states signs and units. `measurement::Quantity` (5 values) and `RawReading { value_milli: Result<i32, PayloadError>, received_at_ms }` (D4). Verify: the types build `no_std`, and their doc states the sign convention and the units [L1]
- [x] 1.2 Done 2026-12-19 [L1]: scenario tests, `too_long`, `out_of_range`, a 10,000-case arbitrary-bytes proptest and the decimal round-trip proptest pass. `parse_raw` (D4), a total parser with no floats. Verify:
  - tests named after the scenarios "Integer current", "Negative power with decimals", "Source unavailable" and "JSON payload", plus `too_long` and `out_of_range`;
  - a proptest of 10,000 arbitrary byte strings up to 1024 bytes (no panic);
  - a proptest that every `i32` rendered as a decimal with 0–3 decimals parses back to the same value [L1]

## 2. `config` and `nvs-map`: the MQTT record

- [x] 2.1 `RecordKey::Mqtt = 7`, `map_code` 0x11 (as settled by 0.4), `KEY_SLOTS` 7, and the map comment updated. Verify: the `nvs-map` tests pass with 7 keys through a collection, and the random power-cut property test is extended with key 7 [L1] Done: `RecordKey::Mqtt = 7` (config), `map_code` 0x11, `KEY_SLOTS` 7 by `RecordKey::ALL`, comment updated; the `nvs-map` tests run on 7 keys (collections, the random power-cut property, the damage tests with a 496 B record) [L1]. The wear tests of `tools/nova-nvs` were re-pinned: 21 became 24 write/erase calls per collecting store, logical reads 10,659 became 12,059 (A12, R6; target figures stay with 6.9). Review fixes (eae2d697): with the largest MQTT record present, 24 calls, 59 reads, 11,686 logical reads, wear 0.0103 erases per write (R6).
- [x] 2.2 `MqttV1` DTO with the `protocol` field (`V5` default, `V3_1_1`), `MqttSettings` with `Secret<64>`, absent and unreadable defaults with `mqtt_config_unreadable`, and `Mqtt` excluded from `records_readable` (D7). Verify:
  - a golden record of the largest `MqttV1`, five 52-byte topics included (496 B, ≤ 512 B);
  - decode, CRC-damage and arbitrary-bytes tests;
  - "Fresh unit" and "Damaged record";
  - `Debug` prints `<redacted>` for the password [L1] Done: `MqttV1`, `MqttSettings` (`Secret<64>`, five named topics), `decode_mqtt`, defaults and `mqtt_config_unreadable`, `RecordKey::gates_image_mark` used by `firmware/esp32/src/validity.rs`; golden `mqtt_v1_largest.bin` (496 B), tests in `crates/config/tests/mqtt.rs` [L1].
- [x] 2.3 `validate_mqtt` (D7). Verify: a test per rule, including an unknown `protocol` value, a NUL byte in the user and in the password, a 53-byte measurement topic, including "Wildcard topic", "Same topic twice" and "Password without user", plus topics under the base topic and the client-id character set [L1] Done: `validate_mqtt(&MqttInput, device_id)`, one test per rule in `crates/config/tests/mqtt.rs`, NUL refused in user and password, `.local` host refused (owner Q1) [L1].
- [x] 2.4 The MQTT job in the `ConfigManager`:
  - stage, store, then bump `mqtt_rev`;
  - refused before the mark, never queued;
  - `busy` while one is staged;
  - Off first and energy last in the writer order.
  Verify: tests "Broker changed" (rev bumped only after the store), "Store fails" and "Before the image mark" [L1] Done: `ConfigManager::stage_mqtt`, `Completion::MqttStored`/`MqttRefused`; tests "Broker changed", "Store fails", "Before the image mark", busy, writer order [L1].
- [x] 2.5 Factory reset order with MQTT before the access-point password and the credentials. Verify: "MQTT password erased by the reset"; a staged MQTT job ends with `MqttRefused` when a reset starts, and `mqtt_rev` is not bumped (F7); the interrupted-reset property test extended with key 7 [L1] Done: `RESET_ORDER` with `Mqtt` before the access-point password; "MQTT password erased by the reset", a staged job refused, a store in flight not applied, and the random power-cut test extended with key 7 [L1].
- [x] 2.6 `nova-nvs provision --mqtt-*`, with the password only on stdin through `--secrets -`; `inspect` reports whether key 7 decodes, never a value. Verify: `tools/nova-nvs` tests, and the README updated [L1] Done: `nova-nvs provision --mqtt-*`, `mqtt_password` from stdin only, `inspect` shows `Mqtt: ok|unreadable`; README updated [L1].
- [x] 2.7 (done 2026-12-19, 2a5053de + ac07b3aa, reviewed by senior-dev and safety-reviewer: kept kinds 1–6 until the mark, `RecordMap::keep_every_kind` in `config_task.rs` `write_due` after the mark, no-op erase and no poison of kind 7 before it [L1]) Keys before the mark (D7, A10; group 2 reviews). Agent: `senior-dev`. `nvs-map`: a kept key set (`Keys`) with a setter, kinds 1–6 at boot; `write_records` writes tombstones only for kept keys without an item; an erase of a key outside the kept set with no item is a no-op; the check is unchanged. `config` / firmware: the kept set becomes every kind at `FormatGate::confirm` (the mark), never before. Verify: `nvs-map` tests: before the mark, a user store on a blank map and a factory reset write no 0x11 item; after the mark, the first store writes key 7's tombstone; a key-7 record already on flash is read and copied before the mark; config spec "Factory reset before the mark" [L1]
- [x] 2.8 (done 2026-12-19: `as_older_image` emulation; 48 of 4,464 cut points latch without 2.7, 0 of 4,448 with it; recorded in A10 [L1]) Rollback check against the 6-key image (A10, config spec "Rollback after an interrupted trial boot"). Agent: `senior-dev`. An L1 test runs the base image's check, as a code table lacking 0x11 (`named_codes` allows it), over maps the 7-key code wrote, with power cuts at every write and erase of a collection: (a) without 2.7, a map holding a 0x11 tombstone, cut after the 0x11 copy and before the last known record's copy, latches `Corrupted` (the finding, kept as a regression witness); (b) with 2.7, every cut point before the mark leaves a map the base check reads with every known record intact. Verify: both cases pass, and the cut-point count is recorded in A10 [L1]
- [x] 2.9 (done 2026-12-19, 6232a51b + ac07b3aa: `present ⊇ needed`, MQTT not required; 8,848 cut points after the mark, none latch; every clause mutation-checked; const assert ties `NOT_REQUIRED` to `ROLLBACK_KINDS` [L1]) First recovery rule (D7 "First recovery rule", A10 residual). Agent: `senior-dev`. `check.rs`: erase the source first when `present ⊇ needed`, with `needed` = the required kinds (all but MQTT) ∪ suspects named on pages other than the source ∪, if the source walks intact, its kinds and its own suspects; the `state != Closed` branch and later rules unchanged; module doc `map.rs:85` rewritten with the proof of D7. Verify [L1]:
  - `residual_first_store_after_the_mark_collecting_before_its_key_7_tombstone` becomes a passing test of config scenario "Power cut in the first collection after the mark": every cut point of the sampled first collecting stores after the mark, none latches, every record reads as before or with the store;
  - `before_the_mark_a_cut_source_erase_that_reads_closed_latches_and_rolls_back_safely`: the trial image now repairs instead of latching; the 6-key check (2.8) still reads every cut;
  - an intact source holding the only MQTT item mid-migration is migrated, never erased (case 2);
  - a damaged source with a damaged MQTT item off it latches as today (case 1);
  - a damaged source with a required kind missing off it latches as today;
  - the counts are recorded in A10

## 3. `api::mqtt`: pure session policy

- [x] 3.1 Done 2026-12-19 [L1]: `api::mqtt::reconnect` (`Reconnect`, `ErrorKind`, `connack_error`), virtual-clock tests. Backoff (D3): 2 s doubling to 60 s with injected jitter, reset after 60 s up, 60 s after a refused CONNECT; `yielded` holds every attempt until resumed, and a resume starts an attempt at once with the backoff reset (I10). The error classification maps the CONNACK codes 0x86/0x87 to `refused_auth` (minimq translates the 3.1.1 return codes 4/5 to them, A19), other refusals to `refused`, and a CONNACK that does not decode to `protocol`. Verify: virtual-clock tests for "Broker restarted", "Wrong password", "Upload refused" and "Upload abandoned", and a mapping test per reason code [L1]
- [x] 3.2 Done 2026-12-19 [L1]: `api::mqtt::dispatch` (`ReadingCells`, `dispatch`), scenario tests and the I3/F3 proptest with yields, resumes and late old-session writes. Dispatch (D4): exact topic → quantity, retained dropped and counted (I1), error replaces value (I2), unknown topic dropped (I4), monotonic receive time (I5), clear on a settings change (I3). Verify: tests "Retained value at subscription", "Live value after a retained one", "Error after a value" and "Topic moved", plus a proptest that random sequences of messages, settings changes, yields and resumes (a store during a yield included) never report a reading received before the last change, with a late write of an old session's rev dropped (I3, F3) [L1]
- [x] 3.3 Done 2026-12-19 [L1]: `api::mqtt::publish` (`Scheduler`), scenario tests and the I8 proptest. Publication scheduler (D8): on change, at most once per 5000 ms, again at 60000 ms; nulls and stale values skipped; `status` `unknown` when stale. Verify: tests "Fast-changing current" and "Stale snapshot", and a proptest that no topic is published twice within 5000 ms (I8) [L1]

## 4. `api`: the installer MQTT route

- [x] 4.1 (done 2026-12-19, e2c1cace + 3e3f5d21, reviewed: `crates/api/src/mqtt/resource.rs`, `crates/api/tests/handlers/installer_mqtt.rs`, 20 tests incl. the secret guard and "Kept password without a user" [L1]) `GET`/`PUT /api/v1/installer/mqtt`: installer session, strict body, `protocol` `"5"`/`"3.1.1"`, the `yielded` state, `password` absent/string/empty semantics, 400, 409 `image_not_confirmed`, 422 `invalid_field`, 503 `busy`/`storage_error`, and the status block (D3, D4). Verify: handler tests for every scenario of "Installer MQTT resource reports settings and status" and "MQTT status names its connection state and last error" ("Status during an upload") and "Installer MQTT resource stores settings", and the secret guard: no response body contains the stored password bytes [L1]
- [x] 4.2 (done 2026-12-19: OpenAPI resource, examples and `mqtt_config_unreadable` warning; `api/check.sh` passes; `api_version` unchanged [L1]) `api/openapi.yaml` with the resource and its examples; `api_version` unchanged (unpublished v1). Verify: `api/check.sh` and the contract test pass [L1]

## 5. Firmware glue

- [x] 5.0 Release gate 1,372,864 B (owner, 2026-12-19; delta `specs/firmware-runtime`, D2, A7). Do it first in group 5. Agent: `esp-firmware-dev`. Done: gate 1,372,864 B; `release esp32` image 1,134,880 B (headroom 237,984 B), the base for 5.1 (cap 1,134,880 + 45,000 = 1,179,880 B); `check-guard.sh` exit 0.
  - `firmware/esp32/build.sh`: `release` gate `1372864`, and the comments of lines 18-20 and 68-73 (TLS reserve 200,000 B, TLS 1.3 only with `embedded-tls` in M6);
  - `firmware/esp32/README.md` (lines 72-74 and 148), the `AGENTS.md` command table ("`release` 1,172,864 B"), and the step names of `.github/workflows/firmware.yml:119` and `nightly.yml:120`;
  - `firmware/esp32/check-guard.sh` still refuses an oversized image.
  Verify: `firmware/esp32/build.sh release esp32` prints `gate 1372864 B`; `firmware/esp32/check-guard.sh` exits 0; `grep -rn '1,172,864\|1172864\|400,000 B kept'` outside `openspec/` finds nothing (`openspec/specs/firmware-runtime` changes at archive) [L1]
- [ ] 5.1 One more station socket slot (`net.rs`), the `mqtt_task` on core 0, and `minimq = { version = "=0.13.6", default-features = false }` with a one-line dependency justification in `Cargo.toml` (no_std, no alloc, MIT, +28,896 B measured by 0.1). Verify: `NOVA_LINT=1 firmware/esp32/build.sh test esp32s3` and the `release esp32` gate pass; `NOVA_SIZE_GATE=<base + 45000> firmware/esp32/build.sh release esp32` passes, with the base (`release esp32` at the change's merge base) recorded here (R7; again after 7.3); the statics delta (`xtensa-esp32-elf-nm -S` on the esp32 ELF, the socket slot included) is recorded in A29; the esp32 core-0 main stack margin from the link map stays at or above 32 KB, or `MAIN_BYTES` is lowered (A3) and the heap given up is recorded [L1]
- [ ] 5.2 Session memory from the heap (TCP 1024/1024, one `minimq` buffer 512 + 1024, the boxed session) with the `try_buffer` floor rule against a constant checked by 6.5, every allocation fallible (`try_buffer` / `try_box_with`; on a failure what was taken is freed, `no_memory`) with the admission sum from `size_of` and buffer lengths (F6), the yield flag and the upload memory count (F1) checked and every allocation taken in one synchronous step (D5), the session's held bytes published for the upload's admission, freed at session end (the task owns the socket outside the session future: after dropping that future, abort, flush ≤ 200 ms, drop, then free; A28, F8); no heap held outside a session; `no_memory` status; the protocol from the settings (`ConfigBuilder::protocol`, clean session under 3.1.1, no will properties); `PacketTooLarge` counted as oversized (D5). Verify: it builds with `NOVA_LINT=1`; L2 in 6.3 and 6.5 [L1]
- [ ] 5.3 Receive loop: every return of `poll()` (a PUBLISH, `Ok(None)` internal progress, an error) counts toward 8 per turn, then `yield_now` (F5), no log per message, cells written under `CS`, counters; DNS bounded at 10 s, each `publish()` and SUBSCRIBE write at 5000 ms (a stalled write is a lost session); the settings change acts between steps (≤ 1000 ms, then abort), the yield and a lost session at any `.await` (D3, D6). Verify: it builds with `NOVA_LINT=1`; L2 in 6.8 [L1]
- [ ] 5.4 Settings watch: the applier (on the store's completion, not the MQTT task) bumps `mqtt_rev` and clears every cell in one `CS` section, in every task state; each cell write carries its session's rev and is dropped in the same section when stale (I3, F3). The signal ends the session (`disconnect()` within 1000 ms, then abort; no will) and reconnects with the stored settings, or on resume when yielded. When a factory reset begins, the session ends and no attempt is made until the restart: `ConfigManager::mqtt()` keeps the erased settings until then (D7). Verify: L1 in 3.2; an L1 test that no attempt follows `factory_reset` in the session policy; L2 in 6.3 and 6.5, and a reset on a connected unit shows no CONNECT on the broker after it begins [L1]
- [ ] 5.5 Publication from the snapshot and the meter (A26), never a JSON render. Verify: L2 in 6.2 [L1]
- [ ] 5.6 Upload yield (D5 as fixed by review 0.6, A30). Agent: `senior-dev` (concurrency on the upload path).
  - `http/upload.rs`: `fw::admit` gets `heap::free()` plus the session's held bytes; after the PIN matched, the upload sets the yield flag and waits at most 500 ms (20 ms polls) for held bytes 0, at once when MQTT holds nothing, never on the `yielded` status (F2); then `Block::take()` as today. Held bytes not 0 in time: 503 `busy` and resume.
  - `ota.rs`: `Block` and the boxed `Update` keep a live upload-memory count (incremented in `Block::take` and `start`, decremented in `Drop`); MQTT resumes only with the token dropped and the count 0, retrying at a 20 ms tick without backoff (F1).
  - The task aborts at any `.await` on the flag (no DISCONNECT, so the broker publishes the will), flushes the RST, frees the session memory.
  - The resume token is created with the flag and travels with the admitted `Upload` (into `ToConfig::Switch`): dropped on every exit before the switch request and by the `config` task on a failed switch; a successful switch restarts with it held.
  - Readings are not cleared by the yield.
  Verify: it builds with `NOVA_LINT=1`; L2 in 6.5 [L1]
- [x] 5.7 (done 2026-12-19: 12,000,000 inputs, no panic, recorded in A19) Fuzz the pinned decoder once (A19, hostile broker). Agent: `rust-dev`. A host harness outside the firmware (scratch, not committed) runs `minimq` =0.13.6's `fuzzing::parse_received_packet` and `drive_packet_reader` with a 512-byte reader on at least 1,000,000 arbitrary inputs of 0–1024 bytes. Verify: no panic, and the run (inputs, time, crate version) recorded in A19; repeat when the pin changes [L1]
- [ ] 5.8 Structural check that MQTT never acts on the charger (F9, spec "MQTT never acts on the charger"). Agent: `rust-dev`. An L1 test in the style of `crates/rapi/tests/unsafe_policy.rs` reads `firmware/esp32/src/mqtt.rs` and `crates/api/src/mqtt*` and fails on any reference to `queue`, the `SLOTS` mutators (`submit`, `submit_exclusive`, `latch`, `run`, `accept_erase`), `ToConfig` or `rapi`. Verify: the test passes, and fails on a planted `SLOTS.submit` line [L1]

## 6. L2 scenarios (emulated chain)

- [ ] 6.1 Harness:
  - a pinned `eclipse-mosquitto` image, by digest, started by `tests/l2/ci-run.sh` on the host;
  - a helper that publishes through `docker exec mosquitto_pub`, and an `nvs` fixture with MQTT settings.
  Verify: `tests/l2/README.md` updated, and `L2_CHIP=esp32s3 tests/l2/ci-run.sh nova smoke-pr` still passes [L2]
- [ ] 6.2 Connect, availability and publication: `online` retained; will `offline` after a chip reset within 60 s (48 s in 0.1); `status` and numbers at the bounded rate. Verify: the new test passes [L2]
- [ ] 6.3 Reconnection and settings: broker stopped and started ("Broker restarted"), another broker host stored while connected ("Broker changed"), wrong password ("Wrong password", under MQTT 5 and 3.1.1), station link cut, and a settings change that moves a topic ("Topic moved"), all without a restart. Protocol 3.1.1 ("Broker set to MQTT 3.1.1"): connect, the will, a retained replay dropped and a live value kept. Verify: the new tests pass [L2]
- [ ] 6.4 Readings: integer, decimal, `unavailable`, JSON, retained (dropped), an oversized message under 3.1.1 ("Oversized packet under MQTT 3.1.1": session ends, counted) and under MQTT 5 ("Oversized message under MQTT 5": withheld by Mosquitto, session up, reading unchanged; if Mosquitto sends it, record that in A23 and expect the session to end), and every reading empty after a restart ("Restart"), all read back through `GET /api/v1/installer/mqtt`. Verify: the new test passes [L2]
- [ ] 6.5 Heap and upload yield: `test_stream_heap.py` gains rows with MQTT connected: idle, 2 streams, and "2 streams + MQTT + upload", admitted after the session ended ("Upload beside two streams and MQTT", "Upload while connected": status `yielded`, the will `offline` on the broker within 5 s of the admission, no attempt until the restart, the grid power reading keeps its receive time). "Upload with MQTT disabled": admitted with no wait (F2). "Upload abandoned" (also abandoned during a sector write: no attempt while the `config` task still holds the block, F1) and "Upload refused": an attempt within 2000 ms of the memory's release (I10). "Settings stored during an upload": the readings empty at once (I3). "Upload with a wrong PIN" and "Second upload during an upload": the session is neither ended nor resumed (I11). A low-heap attempt, with `/debug/heap-leave` holding heap, is refused with `no_memory`, without a reset ("Low heap"). Verify: the rows and scenarios pass; the row "2 streams, MQTT yielded" is within 256 B of "2 streams, MQTT off" (R8); the figures, the session heap constant and the will delay after an abort (A28) are recorded in D2 [L2]
- [ ] 6.6 No flash writes from traffic (I7): 10 min at 1 msg/s on the 5 topics plus 5 broker restarts, with no `config: store` line and `flash_erases.nvs` unchanged. Verify: the new test passes [L2]
- [ ] 6.7 Secrets: after a PUT with a password, no API response, event or console line (`console_support.py`) contains it. Verify: an extension of `test_console_secrets.py` passes [L2]
- [ ] 6.8 Flood (I6): a charge on the simulator, 200 msg/s for 5 min, then 60 s of unthrottled flood (as fast as the broker can send, F5), then mode Off. Pass: worst RAPI gap below 2000 ms, Off stored within 1000 ms, `GET /api/v1/state` answering throughout; also the RAPI frames are only the schedule's (MQTT never acts on the charger). Verify: the new test passes [L2]
- [ ] 6.9 Off behind a collecting store with seven keys and MQTT's heap (A12, R6, F4): rerun `test_off_behind_a_collecting_energy_store` and the installer variant with MQTT connected (1 msg/s on 5 topics) and 2 event streams open, and the `--aged-for-energy` fixture holding a 496 B MQTT record that the collection copies; record `flash.cache_heap_free_worst`; also record the 3-stream figure. Verify: Off stored ≤ 1000 ms with 2 streams; the figures are recorded in A12; if the 3-stream case fails, the owner decides (MQTT floor at `HEAP_RESERVE_BYTES`, or fewer streams) [L2]
- [ ] 6.10 The full suite. Verify: `L2_CHIP=esp32s3 tests/l2/ci-run.sh nova smoke` passes [L2]

## 7. Web UI

- [x] 7.1 (done 2026-12-19, 05eb5054 + 033371a1, reviewed: `Mqtt.svelte`, `MqttEditor.svelte`, `lib/mqtt.ts`, `web-ui/test/mqtt.test.ts` [L1]) The MQTT section replaces its placeholder:
  - the installer form: enabled, host, port, protocol (MQTT 5 default, 3.1.1), client id, user, a password field never filled from the device, base topic, and the 5 measurement topics with their units and sign convention;
  - 422 field marking;
  - clearing the user also clears the password (the form sends `"password": ""` then), because a kept password without a user is 422 on `password`;
  - the help text points to the recipe (8.1);
  - EN and FR.
  Verify: `npm test` covers "Password left untouched", "Refused by validation" and "Open MQTT" [L1]
- [x] 7.2 (done 2026-12-19: `MqttStatus.svelte`, refresh every 5 s while visible, read at once on return, stale reads dropped after a save [L1]) Connection status: state (`yielded` shown as "paused for a firmware update"), last error (`protocol` under MQTT 5 suggests trying 3.1.1, D3), the counters, and per quantity the value with its age or the error. Read on open and refreshed at most every 5 s while visible. Verify: `npm test` covers "Reading with an error" [L1]
- [ ] 7.3 UI checks and build. Verify: `cd web-ui && npm run check && npm test && npm run build`, `firmware/esp32/ui/` regenerated, gzip under 92,160 B, and `NOVA_SIZE_GATE=<5.1's base + 45000> firmware/esp32/build.sh release esp32` passes [L1] UI part done 2026-12-19: check, 431 tests, build; `ui size (zlib-9)` 89,284 B of 92,160 B (+6,494 B); the image growth is counted with 5.1's flash delta at the firmware merge.

## 8. Documentation

- [x] 8.1 (written 2026-12-19, a6fcead9: `docs/mqtt-meter-recipe.md`; HA YAML in the 2024.10+ syntax, not yet run on the owner's HA; owner read pending before L3 group 9) `docs/mqtt-meter-recipe.md` (EN): first the generic contract (any source publishing a raw number per topic: meters with native raw topics such as Shelly Gen1, Home Assistant, Node-RED; every quantity optional), then recipe A (HA automation, recommended for JSON-only sources) and recipe B (zigbee2mqtt `attribute_and_json`), with no retained measurements, units and sign, and the update-period caveat (design "Owner recipe"). Verify: the owner reads it before L3 group 9
- [ ] 8.2 `firmware/esp32/README.md`: the MQTT task, the socket count, the heap rule and the upload yield. Plan M2/M3 updated with the order decided on 2026-12-19. Verify: reviewed with group 5

## 9. Hardware (owner only; agents never tick these)

- [ ] 9.1 Test charger .147 with the owner's broker. OTA the release image, then configure MQTT with recipe A or B. Pass:
  - connected and `online` retained;
  - the ZLinky values appear in the status with plausible ages;
  - a broker (HA) restart reconnects;
  - the Wi-Fi router off and on reconnects;
  - the broker version is noted (A21) [L3]
- [ ] 9.2 Classic ESP32 heap: `/debug/stats` or the state's free heap after start with MQTT disabled, then connected (spec "Heap after start": at least 80 KB), then with 2 streams open, then an OTA upload with them. Pass: the 80 KB bar holds, MQTT goes `yielded`, the upload is admitted and completes, and MQTT reconnects after the restart; the figures go into A3 (its projection of about 89 KB with 2 streams) [L3]
- [ ] 9.3 24 h with MQTT connected. Pass: `flash_erases` unchanged by MQTT (no store lines beyond the energy saves while charging) [L3]

## Workflow follow-up

- Code review per group: a read-only `rust-dev`; `senior-dev` for 2.1 (key codes), 5.2–5.3 (heap, core-0 share) and 5.6 (upload yield: I9, I10, I11). Then `safety-reviewer` on the diff before archive.
- Archive after `m2-phases-energy-meter`, whose `config` factory-reset delta this one builds on, and only once task 6.9 passes (R6) (Q6 answered 2026-12-19: no downgrade below `m2-mqtt-client`).
- Code review of 2.7, 2.8 and 2.9 by a read-only `senior-dev` (record map recovery rules).
- `m2-meter-input` consumes `shared::MQTT_READINGS` and the `RawReading` type unchanged. Its design must bound receive-time staleness (R3) and handle `no_memory`, `yielded` (upload) and every other gap as stale data, through the growing age of the readings.
- **Condition from safety review 0.7 (F9):** no MQTT reading may raise a current limit on its receive time alone. `m2-meter-input` bounds source staleness and does not trust a burst after a reconnect.
- **Condition from the safety review of 2.7–2.9:** after a double fault the MQTT record reads absent (disabled, no warning). `m2-meter-input` treats "shedding configured, MQTT source disabled or unconfigured" as stale data and applies the safe cap, with a visible fault; the shedding enable flag, limits and fallback current live in a required kind (installer record), never in the MQTT record.
