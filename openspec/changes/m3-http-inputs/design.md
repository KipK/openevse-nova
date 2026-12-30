# Design

## Context

See [proposal.md](proposal.md) for scope. This changes authorization and the inputs used by load shedding, solar charging, energy accounting and session limits. All behavior below is **proposed**. The baseline is a source review. No new firmware behavior has been verified at L1, L2 or L3.

### Evidence and assumptions

| Baseline or question | Evidence or probe |
|---|---|
| Twelve fixed quantities, signed i32 in thousandths, live and retained times | `crates/evse-core/src/measurement.rs:5–38,95–155` |
| One snapshot, separate settings and meter revisions. Configured meter bits are zero when MQTT is off | `crates/api/src/mqtt/dispatch.rs:105–119,168–219,238–282` |
| Control initializes readings before its first turn and consumes a snapshot each turn. The network side applies stored settings | `firmware/esp32/src/control.rs:94–103,629–644,693–697`, `firmware/esp32/src/mqtt.rs:250–259` |
| An absent cell can leave old data in use. Errors retain the accepted voltage and dynamic limit | `crates/evse-core/src/shedding/inputs.rs:245–275`, `crates/evse-core/src/grid.rs:44–85` |
| Current source restrictions and HTTP access witnesses | `crates/api/tests/grid_readings_built_by_dispatch.rs:1–27`, `mqtt_never_acts.rs:1–25` in the same folder, `crates/api/src/route.rs:84–102,217–234` |
| 1024-byte JSON body, 80-byte Authorization, duplicate bearer rejected, existing randomness and digest support | `crates/api/src/guard.rs:666–679`, `firmware/esp32/src/http.rs:38–42,438–483`, `firmware/esp32/src/rng.rs:42–66,93–107`, `crates/api/Cargo.toml:25–37` |
| Settings record versions, lengths, permitted entries and reset order | `crates/config/src/schema.rs:31–50,299–359`, `codec.rs:13–35`, `formats.rs:13–35`, `manager.rs:100–125` in the same folder |
| New record fit and damage behavior require a probe | `crates/nvs-map/src/map.rs:221–257,309–317`, `map/check.rs:18–56`. Checked by task 0.1 |
| One core-0 executor runs the HTTP handlers and the completion of the stores, with no `.await` from `done` to `deliver` | `firmware/esp32/src/config_task.rs:380–393`, guarded by a structural test (3.3) |
| Longest JSON representations, task frames and available target space with the new paths | Lengths checked (task 0.2): the longest bodies are 658 B (PUT measurements) and 445 B (report), head and body 1,522 B of 2,048, the longest answer 2,828 B of 3,408. Task frames: target gates in group 6. Baseline limits in `openspec/specs/firmware-runtime/spec.md:154–174` and `firmware/esp32/build.rs` |

## Goals / Non-Goals

One accepted value has one origin and one receipt time. Both transports feed the same control and presentation paths. The implementation adds no control loop, network listener, long-lived connection, direct RAPI path or persistent report queue. Keep the existing rules for MQTT retained messages, MQTT commands and settings-page access.

## Decisions

### D1. A partial report is a sample

Use two new v1 routes and the existing JSON guards. The installer PUTs store configuration and reset readings, which makes them unsuitable for periodic data. Keep the existing v1.1 document version convention for additive work on the unpublished API. Describe the decimal numbers, additional error codes, routes, access precedence and schemas in `api/openapi.yaml`. Publish copyable examples with placeholders only.

```http
POST /api/v1/inputs/measurements HTTP/1.1
Host: nova.local
Authorization: Bearer <input-token>
Content-Type: application/json

{"grid_power_w":-2300.5,"grid_current_l1_a":12.5,"grid_voltage_v":231.4}
```

```http
POST /api/v1/inputs/vehicle HTTP/1.1
Host: nova.local
Authorization: Bearer <input-token>
Content-Type: application/json

{"soc_pct":62.4,"range_km":285,"charge_time_left_s":null,"charge_limit_pct":80}
```

In `api`, use a bounded field visitor or a presence mask plus a nullable value. A single Option loses the distinction between absent and null. Reject duplicate names. No name needs an escape, so one written with an escape is unknown. Validate the whole shape before the field checks in [http-inputs](specs/http-inputs/spec.md). Report the first failing field in quantity order. Apply the range choice to null too.

**Same units as MQTT** (owner, 2026-12-30): A, V, W, %, km or mi and s, with decimals. The API uses integer mA and mV for settings, but these fields carry sensor values. With mA, `12` meant as amperes would be a valid 12 mA and would hide the load from load shedding; with A, `12500` meant as milliamperes is out of range and refused. A sender uses the same value for either transport. Hand the text of a JSON number to the parser that MQTT uses, `parse_raw` (`crates/evse-core/src/measurement.rs:216`), so that both truncate to thousandths alike, without floating point. Check the JSON number grammar first: `parse_raw` also takes forms that JSON refuses. Request bodies are read by `crate::json::read`, which already refuses duplicate, unknown and escaped names and trailing bytes. One new type of it takes the text of the number (digits, `-`, `.`, no leading zero, 32 characters at most) and hands it to `parse_raw`; `Option<Option<_>>` keeps null and omission distinct. Truncation comes before the bounds: 480.0009 V is accepted, 79.9999 V refused. A 422 of a report names the field without `min` or `max`, because the bounds of the error envelope are unsigned. Measured in the release esp32 image: 1,968 B for the reader, both bodies, the range table and two routes, 52,816 B of headroom left (task 0.3). Use a distinct `unavailable` payload error for HTTP null. Existing MQTT parsing and diagnostic codes stay intact.

Scope of atomicity is the latest-reading snapshot for **one** POST. Two POSTs can be observed separately. No promise that control saw a reading already superseded by a later one. Only the latest value per input is consumed. Reports carry no client age, retained flag or sequence. Each committed request renews its fields even if the numeric values repeat. A repeated pre-plug SOC or range remains ineligible to reach a limit until a different live value arrives (session-limits, lines 196–221). Senders must serialize updates per input, send only fresh samples and discard buffered or uncertain sends. A delayed or replayed valid report can look new. Of two overlapping reports the last one to end wins, even if it was sent first: it cannot raise a cap alone, it can delay a fall, and the guide asks for no overlapping runs. A sender that repeats a dead sensor keeps it live: the guide checks `last_reported`, as for MQTT. A settings save or a restart forgets which SOC was known at the plug-in, so a repeat of an old one can end a charge early at a session limit: the guide sends the values of the car on change only (accepted residual, safe side, the same over MQTT). The token provides no proof of measurement time.

A dynamic power limit is optional and never expires: one report per change is enough, and the configured limit applies without one (owner, 2026-12-30). Nova forgets the received limit at a restart and at a save of the MQTT or measurement settings (D4.5). Over MQTT a retained message brings it back at once; over HTTP the configured limit applies until the next report. The configured limit is the one of the supply, so this is safe. The help and the guides say it, and that a sender may repeat its limit from time to time to get it back sooner. No period is asked for.

### D2. Separate authorization

Add a token-only gate in the route table: a row without `Access`, whose body opens with a witness of its own, like the login. Apply Host, Origin, method, size and media-type guards first. On the input routes check claimed state and the input bearer before parsing JSON. Refuse unavailable authorization with 401 and never count it as a PIN guess. Pin lockout applies to management operations that check the PIN. Keep ordinary LAN commands open under existing rules. The input bearer has no effect on a route that already ignores credentials.

Access owns GET and POST `/api/v1/installer/input-token`. Reuse the installer session, current PIN verification and lockout path for mutations. Issue replaces the sole existing token. Use a fresh 32-byte draw with a dedicated purpose in the firmware RNG and adjust its first-draw bookkeeping. Reject entropy failure with 503 `busy` before storage. Encode as 64 lower-case hex characters (71 bytes with the scheme). This cannot be confused with the 32-character installer bearer. Persist SHA-256 of the decoded random bytes and use the existing constant-time comparison facility. Keep the plaintext only through the single no-store response. Exclude secrets from all formatting and fixtures except synthetic test credentials. Explicit replacement or revocation is independent of PIN changes so a normal password change does not interrupt the meter.

Commit token changes in the configuration writer and publish the verifier before success, including after client loss. A report checks the token after its body, with no `.await` before the commit, so a retired token cannot commit one. Keep the state of the PIN check in a `HeapCell`, never in the connection future; draw the random bytes before the lockout is touched, as `auth.rs` does; `FIRST` of `rng.rs` grows by one. The answers of the token and of the reports fit `ERROR_BUF`. Close the connection after the answer to a report: 3 of the 7 station tasks serve commands. Already accepted reports keep aging. Erasing accepted data on revocation could lift a lower dynamic limit. The owner must be shown this distinction. Rotation affects all senders sharing the token. Per-sender permissions and token lists would increase provisioning and revocation complexity and are outside this first version.

### D3. Source selection and compatibility

Use the keys under each existing `readings` object as the closed vocabulary of `http_inputs`. Measurements allows `grid_power`, `grid_current_l1`, `grid_current_l2`, `grid_current_l3`, `grid_voltage`, `grid_power_limit`, `battery_power`, `solar_power`. Vehicle allows `soc`, `range`, `charge_time_left`, `charge_limit`. Keep the old required fields, topic validation, optional-topic merge, page policy and stored range unit. A conflicting topic after merging is an error. Empty topics do not consume subscription slots. An omitted list preserves the saved selection. No hidden or standby topic survives a switch to HTTP.

Example of a complete vehicle PUT with SOC over HTTP, range over MQTT and the other two disabled.

```json
{"http_inputs":["soc"],"soc_topic":"","range_topic":"car/range","range_unit":"km","charge_time_left_topic":"","charge_limit_topic":""}
```

Keep one combined record per existing group in `config`. Use fixed version 0x81 with one u8 mask per group in the documented order, least significant bit first. Reject unknown bits and bit/topic overlap. An optional entry could disappear on downgrade and change a shedding input. Decode 0x80 with empty masks (0x81 is the 0x80 value followed by the mask, one byte longer) and retain its encoding for empty masks so an existing full MQTT record still fits. Enforce the 560-byte bound including the new byte and keep the exact `texts_too_long` excess. No extra write to migrate at boot.

Give the verifier its own fixed record, key 10, version 0x80, map code 0xC0 (0x22 shares its bits with four other kinds, 0xC0 with two), maximum 64 B. Avoid coupling PIN recovery or vehicle saves to token loss. In `nvs-map` account for it as an optional kind for collection, protect against regression like RFID and use a durable tombstone on revocation. Include it in the key cache, damage and torn-write tests and reset order before provisioning. Largest items (checked) 3280 + 80 = 3360 B of 4088 B. A missing verifier denies all reports. It joins `NOT_REQUIRED` and `NEUTRALIZED_ON_REGRESSION`, and the kinds that `gates_image_mark` lets through: a damaged token never rolls an update back. A revocation without a record writes nothing; an unreadable record is erased. Damage to the data of the newest token item leaves the other records readable; other damage to a token item can latch the whole map, as for every record, and the PIN then reads recovery required (`config-storage`). A retired verifier never came back under a cut at any byte, a single flipped bit, or the sampled double flips (task 0.1). Accepted residuals: the trailer byte of the retiring item turned from 0x00 to 0xFF while it is the last item written, its page or the end marker of the previous page erased, or a lost write whose read-back is refused too. The token of an issue and the state of its PIN check are not wiped from the heap and the stack once freed, as for the sessions. A flash fault that loses the credentials and the installer record but keeps the token, without latching the map, leaves the old token valid after the new claim: it can only send readings of the inputs still set to HTTP, the status reads configured and the installer can revoke it. Keep `nova-nvs` inspection value-free.

### D4. One shared hand-off

Keep `ReadingCells` as the only producer of readings together with its dispatch code in `api`. Add a bounded typed HTTP commit path there. Retain the structural guard against construction elsewhere. HTTP parsing, hashing, storage and serialization run outside the critical section. No heap allocation, blocking, await or controller call inside the commit.

1. Before the body, keep only the revision of the group: the meter revision for measurements, the general one for the vehicle. A vehicle save therefore never refuses a meter report (I5). The existing header processing rejects a duplicate Authorization.
2. After the body, one synchronous function, like `schedule_path::put`. It hashes the token and parses the body first, before the lock of the config manager, which is a critical section, and refuses nothing yet. Under the lock: claimed unit (else 401), token (401), factory reset (503, the existing `resetting`, also true while an abandoned reset still pauses the charger), revision (409), body with the current mask and range unit (400, 422), commit. No `.await` between the token check and the commit; the completion of a store runs on the same core-0 executor, so nothing falls between them. Commit in `mqtt/dispatch.rs`, where the critical section compares the revision again. The commit takes a witness that only the token check makes, and a structural test allows one call site, in a function that is not `async`: no other module can make a live reading.
3. The commit takes one monotonic time common to every key, with the floor that `store` has per cell. All or none. MQTT live counters and retained state remain exclusive to broker traffic. A requested restart waits up to 10 s, an unattended one up to 60 s, so reports are accepted until then: refusing them would make the meter stale and apply the fallback.
4. Initialize the masks and verifier before requests and the first control turn. MQTT subscriptions use only selected topics. Meter availability is the union of enabled MQTT topic bits and HTTP selections. One topic counts with MQTT disabled too, that of battery power while grid power comes over HTTP: battery first works without a battery that has no source, and would charge the car from it (safety review of group 3, M1). Distinguish no usable source for any required input from one missing input among otherwise available required sources. Vehicle presentation includes every selected source regardless of connection status. An HTTP selection without a working token can receive nothing, so it remains waiting or ages out. Retain the existing MQTT-only disabled behavior.
5. Keep existing reset boundaries. A successful save of MQTT connection settings or measurement settings clears **all** raw readings, even HTTP, advances both revisions and clears effective voltage and dynamic limit at the meter revision. A vehicle save clears only car readings and advances only the general revision. Token operations leave both data revisions alone. Broker loss, reconnection or yielding to OTA alone never clears HTTP values. Existing update holds and request admission rules remain in force.

`evse-core` continues to evaluate the snapshot once per turn with the existing minimum caps, permission gates, holds, fallback, two spaced readings and vehicle plug-in rules. No special HTTP path through the algorithms. Effective voltage and dynamic limit remain sticky across invalid samples. Only a new valid value, a meter revision change or a restart replaces or clears them. Normal commits such as reaching a session limit are independent of volatile ingestion.

### D5. Presentation

Keep public state and event schemas and MQTT output names. Drive vehicle field presence, limit availability, MQTT publication and Home Assistant discovery from selected quantities instead of nonempty topic strings. Update `api/mqtt.md` accordingly. Keep discovery opt-in. The existing Measurements and Vehicle rows select the source, retain unsaved edits and show the applicable field or topic, units, raw age and errors. Access alone issues or revokes the token. Avoid fetching protected token status from an open page. Explain setup, reset effects and recovery in English and French.

The gzip budget of the UI is 131,072 B and 4,007 B remained on 2026-12-30 (`tools/ui-size.sh`). The badge pages alone took about 2,300 B. A prototype of this change costs 2,200 B (sources 615, HTTP guidance 399, token on Access 1,186), about 2,450 B with the help buttons: some 1,550 B stay free (task 0.4).

## Risks / Trade-offs

**A revocation never fails open** (safety review H1). `put` of `nvs-map` reports a store as done, and latches the map, when its read-back is refused three times (`crates/nvs-map/src/map.rs:835–853`); its contract serves the other records and stays. So a revocation drops the verifier in RAM before its store and never restores it, and a token store that ends with the storage read-only counts as failed: no verifier in RAM, 503 `storage_error`, status still configured. An old token can then only return after a restart, and the answer told the installer that the revocation failed.

| Operation | Error or interruption | Power cut or restart | Race, stale input or client loss |
|---|---|---|---|
| Accept a report | Reject before mutation. Null is an accepted error reading | Boot clears RAM. Refuse commits during a factory reset, accept them until a restart | Check token and revision after the body, without an `.await` before the commit. A lost answer after commit leaves the batch accepted. No delayed jobs |
| Store source settings | Old configuration remains on definite failure. Reject before image confirmation | One complete old or new record, no old samples | Serialize competing stores, return busy. Apply committed changes even if the client leaves. Discard old session packets |
| Issue or revoke | Wrong PIN, entropy failure or failed store discloses nothing. Deny authorization on unreadable verifier | Old or new complete record before acknowledgement. Confirmed revoke survives reboot | Serialize token writes. Check session, claim, reset and image mark again when the token job is staged, after the PIN check. Lost issue response requires replacement. A stale completion must never restore the old verifier |
| Reset | Keep the current retry order and block reports during reset | Off stored first, verifier erased before credentials, only a claimed unit can authorize input | Ongoing reset owns the writer even after disconnect |
| Restart asked during an issue, a revocation or a source store | The restart waits for the writes under way | Old or new complete record | The answer may be lost: status after the restart tells |
| Publish a finished store | None: `done` and the publication run without an `.await` on the core-0 executor (`firmware/esp32/src/config_task.rs:380–393`) | Read again at the start | A handler sees both or neither |
| Evaluate inputs | Null invalidates a normal sample. Rejection leaves old values aging | No recovery credit across boots. A dynamic limit over HTTP is absent until its next report | Silence or network loss follows existing per-input rules. No switch to a second feed or relaxation of fallback |

Plain HTTP allows interception and replay. Document trusted local network use and immediate rotation after suspected exposure. A sender can misreport data within the bounds. The device cannot measure its accuracy. A replaceable token reduces exposure of installer credentials. It does not authenticate the charger to the sender.

### Invariants for review

- I1. Only a current token and matching source selection can commit an entire report. Nothing rejected refreshes a reading.
- I2. No partial observation, client-assigned time, cross-field refresh or retained HTTP value is possible.
- I3. Each required input must independently recover. A switch, revocation or silent source cannot bypass a cap, gate, hold or dwell.
- I4. Revocation survives restart. Neither optional page access nor a stale handler can restore input authority.
- I5. Reports alone never write flash, submit commands or starve control. Vehicle-only edits leave the meter untouched.

## Migration Plan

Accept older settings without rewriting them. Leave token authorization disabled until explicit issue. Block new formats, new kinds and new tombstones until the image mark. Keep automatic rollback readable. A manual downgrade after confirmation is not supported before publication (owner): no code, test or guide for it. For deployment, configure a sender and check live readings and ages before relying on them. A return to MQTT requires explicit source selection and fresh readings. Revoke the token when no longer used.
