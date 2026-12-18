# Design

## Context

- See proposal.md (Why). The consumer contract comes from `m1-charge-control` design D7, D9, D11 and D12:
  - `Charger::new(ChargerConfig { installer_max_ma, link: LinkConfig, resume_dwell_ms }, UserSettings { mode, permanent_ma, temporary: Option<TemporarySetting { limit_ma, set_at_unix_s, until_unix_s }> })`;
  - `state().settings` is the persistence source, not events;
  - restored settings are clamped by the charger with a warning;
  - `set_wall_clock(now_ms, unix_s)`;
  - `set_installer_max(now_ms, max_ma)` changes the maximum in place (no rebuild); 0 is accepted and closes the gate.
- Resolver (`m1-rapi-link-and-constraints`): an installer maximum below 6000 mA closes the gate "installer configuration invalid".
- Runtime is provisionally esp-hal + Embassy, dual core: network on core 0, control on core 1 (plan M1 note). The `nvs` partition (0x9000, 0x5000 = 5 × 4 KiB sectors in both upstream tables, spec §21.7) belongs to Nova.
- ESP32 flash erase/write disables the flash cache, which stalls code running from flash on **both** cores. Evidence: ESP-IDF docs, "SPI Flash API concurrency constraints" (https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/peripherals/spi_flash/spi_flash_concurrency.html). Whether esp-hal/esp-storage behaves the same way (stall or cache fault) is unverified. A 4 KiB sector erase on typical NOR parts takes tens of ms, up to a few hundred ms worst case (datasheet class figure, not measured).
- Safety review 2026-12-08 (verdict FIX): items 1–5 and follow-ups are folded in below.

## Goals / Non-Goals

**Goals:**
- every byte sequence read from storage yields a valid, safe configuration;
- no setting silently rises after a restart, a corruption or an interrupted operation;
- a lost credential never reopens the claim on a commissioned unit;
- flash wear is bounded under hostile API use;
- the whole crate is L1-tested.

**Non-Goals:**
- the flash backend and SNTP socket (firmware integration);
- auth and transport (`m1-api-v1`);
- MQTT, energy and RFID records (added later under the same rules);
- timezones;
- exposing the heartbeat interval: it stays the `LinkConfig` default of 30 s (review item 5).

## Decisions

### D1. New crate `crates/config`, sans-IO, no storage trait
- The `ConfigManager` takes the stored records at boot (`load(&[(RecordKey, &[u8])])`) and returns the decoded configuration with a status per record. At run time:
  - `observe_settings(now_ms, &UserSettings)` stages a user write when the settings differ **in value** from the last settings stored or in flight (review item 3). The reference is a value, so it survives anything that restarts `settings_rev`;
  - `stage_installer`/`stage_system`/`stage_credentials` validate and stage. `stage_installer` returns an `InstallerTicket` that the job's completion echoes back (D6). One job per record is pending at a time: staging another while one is queued or in flight is refused with `Busy` (a retry of an unsaved decrease is replaced instead);
  - `poll_write(now_ms) -> Option<Step>`: `Step::Run(Op)`, where `Op` is a write `{ key, bytes }` or an erase `{ key }`, which the firmware performs and reports with `done(key, ok)` (`key` is a consistency check); or `Step::Report(Completion)`, the end of a job that needed no flash operation (dropped by a factory reset, or a record that failed to encode). Every staged installer, system or credentials job ends with exactly one completion, so the API's wait for it needs no timeout;
  - `next_deadline_ms()`.
- Tests drive it with a `BTreeMap` in test code; that is the "in-memory store". The firmware backend is a loop of about 20 lines around the flash map.
- `no_std`, no allocator: records are at most 512 bytes (`heapless::Vec`). The largest is `system`, about 470 bytes with 4 extra host names of 64 bytes (D3); it was 256 before them.
- The `Charger` is never rebuilt for configuration in M1 (charge-control D12). If a later change needs a rebuild, it must start from the live `state().settings`, not from the stored record.
- Rejected: a `Store` trait. The likely backend (`sequential-storage`) is async while host tests are sync, so a trait would force async into the domain crate or a blocking shim into firmware. A trait would also hide the ordering that D6 and D8 must control.
- Rejected: putting the code in `evse-core`. Persistence is not charging logic.

### D2. Four records, postcard payload, versioned envelope with CRC
- Keys: `user` (1), `installer` (2), `system` (3), `credentials` (4).
- One API resource maps to one record, so each change is one atomic write (`m1-api-v1` D3; review item 7). A limit change never rewrites the Wi-Fi secret, and one corrupt record does not take the others with it.
- Envelope: `key u8 | version u8 | postcard payload | CRC-32 LE` over everything before the CRC. The CRC is checked even when the backend has its own, because the record must be self-validating whatever the backend.
- Payloads are **persisted DTOs** (`UserV1`, …) in `config`, converted to and from domain types, so an `evse-core` refactor cannot silently change the flash format.
- postcard: `no_std`, no allocator, documented stable 1.x wire format, small code. Rejected: hand-written layouts (more code to fuzz). Rejected: serde on domain types.

### D3. Schema v1 and validity ranges
| Record | Fields | Valid (absolute) range |
|---|---|---|
| user | mode, `permanent_ma`, temporary {`limit_ma`, `set_at_unix_s`, `until_unix_s`} | mode Normal/Off; limits 6000..=80000 mA; `set_at_unix_s` ≥ 1767225600; 60 ≤ `until − set_at` ≤ 86400 s |
| installer | `max_current_ma` | 6000..=80000 mA |
| system | `nominal_voltage_mv`, `hostname`, `wifi_ssid`, `wifi_psk` (secret), `sntp_server`, `extra_host_names` (last field) | 100000..=260000 mV; RFC 1123 label ≤ 32 (lowercase, no trailing dot, not `localhost`: the API Host/Origin allow-list includes it); SSID empty or 1..=32 bytes of UTF-8 without U+0000..=U+001F (NUL truncates in the C ESP-IDF APIs); PSK empty or 8..=63 printable ASCII (no raw 64-hex PMK); host name or IPv4 ≤ 64, empty = SNTP off; extra host names: 0..=4 entries, each a host name per the rule below |
| credentials | `installer_pin: PinRecord { alg u8, iterations u32, salt [u8;16], hash [u8;32] }` | alg = 1, iterations 1000..=100000; produced and checked by `m1-api-v1` |

- Review item 4: **record validity uses absolute ranges only.** A user limit within 6000..=80000 mA but above the installer maximum is valid, and the charger clamps it (charge-control "User settings boundary").
- `ChargerConfig` = `installer.max_current_ma` + `LinkConfig::default()` with `voltage_mv` from `system`. The heartbeat stays 30 s (review item 5: an interval below about 10 s would cause spurious 6 A fallbacks, given the 2000 ms reply timeout, the controller blocking 1–5 s (audit §3) and flash stalls). `resume_dwell_ms` stays the default.
- **Extra host name rule** (owner decision 2026-12-08, `m1-api-v1` D9): 1..=64 bytes; lowercase LDH labels per RFC 1123 (1..=63 bytes, `[a-z0-9]` at both ends, `-` inside) joined by single dots, so no leading, trailing or double dot; last label not all digits (no IPv4 literal); not `localhost` or `*.localhost`, nor the loopback aliases `localhost.localdomain`, `localhost4`, `localhost6`, `ip6-localhost`, `ip6-loopback` (the loopback aliases of a stock `/etc/hosts`) or names under them; not `local` or `*.local`. Single-label names and duplicates are valid. A refusal on write names `extra_host_names` with length bounds 1..=64.
- **On read, a list breaking the rule is dropped, not the record** (design review 2026-12-08). The realistic trigger is a later firmware tightening the rule; making the whole system record unreadable would cost the Wi-Fi settings. If the record decodes and every other field is valid but any extra name breaks the rule, the whole list is replaced by an empty one and the warning `extra_host_names_dropped` is raised until the next successful system write. This fails closed (fewer allowed names). A record that does not decode (e.g. a name over 64 bytes or more than 4 names) stays unreadable (D4). The label check is one public function (`config::validate`). (It was also reused by `api::guard` for a DHCP-lease domain until the owner decision 2026-12-10 removed that, `m1-api-v1` D9.)
- Validation runs on read and on write. A refused write names the field and its bounds.
- Run-time application:
  - installer maximum → `set_installer_max` in place (charge-control D12): a decrease is the next control frame, and user limits are clamped and then persisted (they differ in value);
  - `system` → at the next Nova restart.

### D4. Missing and unreadable records (safety; review items 1 and 2)
"Present" means the key exists in storage, readable or not. "Fresh" means **no installer record is present**.

| Situation | Result |
|---|---|
| installer absent | installer max 0 → gate closed until commissioning (owner Q1) |
| installer present but unreadable | installer max 0 → gate closed, warning |
| user absent, installer absent (fresh) | Normal, limit follows the installer max (6000 mA while it is 0), no temporary; nothing is written, because an absent record gives the same settings again |
| user absent, installer present | **Off**, 6000 mA, no temporary, warning (absent and unreadable are indistinguishable after a fault) |
| user present but unreadable | **Off**, 6000 mA, no temporary, warning |
| credentials absent, installer absent | unclaimed (trust on first use, `m1-api-v1` Q2) |
| credentials absent while installer present, or credentials unreadable | **recovery required**: no claim and no login; installer routes answer `recovery_required`; only a physical NVS erase recovers (D8) |
| system absent or unreadable | no STA, hostname `nova-<id>`, SNTP `pool.ntp.org`, 230000 mV, no extra host names; warning if it was unreadable |
| system readable, an extra host name breaks the current rule | record kept, extra host names empty, warning `extra_host_names_dropped` (D3) |

- A newer-version record (downgrade) counts as unreadable. It is overwritten at the next save of that domain, except credentials, which stay in recovery. A downgrade can therefore need recovery; this is documented.
- **Commissioning** = storing an installer maximum while no readable installer maximum runs: the record is absent, or present but unreadable (S4). It is decided when the write starts, not when it is staged. Staging an installer maximum needs a claimed unit (`StageError::NotClaimed`): defence in depth, since installer routes already need a session, and the reason a commissioned unit never lacks credentials.
  - Write order: the user record first (current mode, permanent limit = the new maximum, no temporary), then the installer record. A cut between the two leaves "fresh" with a user record, and commissioning runs again.
  - Re-review item 2: `set_installer_max` only clamps, so the live permanent limit would stay at 6000 mA and value-based persistence would write 6000 back after 30 s. The commissioning apply is therefore one core-1 message that runs `set_installer_max(max)` and then `command(SetPermanentLimit { limit_ma: max })` back to back, using existing charge-control calls only. After it, the running and stored permanent limits are both the new maximum.
  - With a vehicle plugged in, commissioning opens the gate, and charging starts after the 30 s resume dwell (the closed gate was a Nova pause). The UI must say so (UI follow-up).
- **Installer maximum below 6000 mA** (absent or unreadable record): the charger clamps the user limits to 6000 mA, which is not the user's choice (S2). User writes then keep the stored limits and store only a mode change; a change of limits only is not written.
- `<id>` is passed in by the firmware (last 3 MAC bytes, hex).
- Rejected: falling back to 6000 mA for an unreadable installer record. It would charge on an installation whose rating Nova no longer knows.
- Rejected: an unclaimed state after lost credentials. A LAN client could claim the unit and raise the maximum to 80000 mA above the real installation rating. The only bound left would then be the controller's own maximum.

### D5. Migration
- One decode function per stored version, each migrating to the current DTO. v1 is the only version now.
- Golden records for every released version live in `crates/config/tests/golden/` and never change. A test decodes each one.
- Adding a field means a new version **once that version is frozen**. A version freezes with the first image that writes configuration to flash on any unit, including a bench unit with a development image (design review 2026-12-08); from then on its golden records never change. No image has written configuration yet, so v1 is still open: `extra_host_names` is appended to `SystemV1` in place, the version stays 1, and the golden `system_v1.bin` is regenerated (task 2.5). Whoever first flashes a config-writing image records the freeze here.

### D6. Write semantics and wear
- **Backend contract** (firmware integration): replacing or erasing one record is atomic. After a power loss the record reads as the complete old bytes or the complete new bytes (or as absent, for an erase). The CRC turns any violation into "unreadable", which D4 handles safely. The backend reports `done(ok = false)` only when the old record is intact; if it cannot tell, it reports `ok = true` or treats the record as torn (unreadable at the next boot), never "failed" over changed bytes, because a failed installer increase is reported as "nothing changed". Recommended backend: `sequential-storage` map on `nvs`; its power-fail behaviour is unverified until the power-cut task (L3).
- **User settings: apply, then persist, coalesced by class:**
  - a pending change to **Off** is never rate-limited and goes before every other queued job (credentials, system, installer change or retry, commissioning halves; a reset starts with its own Off write) (re-review item 7, second safety pass). It is therefore written within 1000 ms provided writes succeed and the operation already in flight, at most one, ends within that time. **Degraded case (owner decision 2026-12-12, m1-firmware-integration D7):** a store in flight that collects a page with fewer than its 24 hot read cache lines (free heap low) can take longer than that, so the bound is then 5000 ms from the change, a user store already in flight included (a degraded Normal store in flight when an Off arrives keeps Normal stored until the Off's own store ends), provisional until task 9.4 measures it on silicon (the uncached collecting store took 3,287 ms at rest on the bench). The same bound applies to Normal (the safe direction); the failed-write retry and the flood scenario keep 1000 ms. The Off itself does not wait for the store (spec "Off applies before it is stored"): the command path (`firmware/esp32/src/command_path.rs`, `submit`) goes to the control turn through `SLOTS` and `CMD` and never waits for the `config` task. What it can wait for: its HTTP handler shares the core-0 executor with the `config` task, so each time it is ready to run, up to one yield period of the store (10 ms of the map's run time since the `config` task last really resumed, plus a flash call that ran in it without pending, a sector erase about 50 ms; 4,096 reads at the latest if the clock stalls; m1-firmware-integration D7), and the control turn only by the flash operations that run during it, each holding core 1 for one operation (a sector erase about 50 ms; uncached reads hold it briefly but as often as every 47 µs, so a turn can be slowed by many holds; in the single-core layout the control thread is the top-priority esp-rtos thread and preempts the store between flash operations, `firmware/esp32/src/cores.rs`, so it does not wait for the yield). Only the record that survives a restart is late. The commissioning pair needs no atomicity for this: an Off stored between its halves keeps the commissioning limits, and a cut there leaves the unit fresh (D4);
  - a pending change to **Normal** is written within 1000 ms, at most one Normal write per 10000 ms. Because writes follow value changes, Off writes ≤ Normal writes + 1;
  - a change of limits only (permanent, temporary, expiry) is written 30000 ms after the first unsaved change, latest value.
  - The Normal floor (10000 ms after the last Normal write) takes precedence over the 1000 ms retry of a failed write.
  - When the settings return to the stored value, nothing is unsaved: a pending failure and its retry are cleared, so the next change waits its full class delay (S3).
- **Wear, measured** (m1-firmware-integration task 7.2; `sequential-storage` map over 5 × 4 KiB sectors, 10^5 erase cycles each). One user write (Off/Normal toggle or limit change) costs **at most 0.0099 sector erases**, garbage collection included, and at most one erase per store. L1 (`tools/nova-nvs/tests/wear.rs`, 10,000 writes per pattern on the L2 fixture unit and on the largest unit): 0.0062 to 0.0067 without a temporary limit, 0.0075 to 0.0078 with one on every third write, 0.0096 to 0.0099 with one on every write (the largest user item, so a page holds fewer). At L2, through the API (1,000 Off/Normal writes with limit changes, no temporary limit, esp32s3 emulated): 3 erases, one collection every 152 writes once the free pages were used (0.0066 per write; the L1 replay of the same sequence gives 0.0062). The map rotates through its pages, so the erases spread over the 5 sectors. At the worst rate, 0.0099:
  - an automation changing the limit every second → 1 write/30 s = 2,880 writes/day → ≈ 28.5 erases/day, ≈ 5.7 per sector → **about 48 years** (about 71 years without temporary limits; owner target: ≥ 20 years in normal use);
  - hostile mode toggling → ≤ 2 writes per 10 s = 17,280 writes/day → ≈ 171 erases/day, ≈ 34 per sector → **about 8 years of continuous attack** (about 12 years without temporary limits).
  - Pause and resume are never persisted (not user settings).
  - Every image reports its erases since boot per partition (`GET /api/v1/info` `flash_erases`, RAM only), so the daily rate of a real unit can be read (L3).
- **Power-loss windows:** a limit change can be lost within 30 s, which brings back an older limit, still bounded by every cap. While writes succeed, an Off (or the Off a factory reset stores first) is lost only if power fails within 1 s of it; a Normal can be lost within 10 s under toggling (the safe direction). A lost Off after a power cut that also reboots the controller can let charging resume; the risk is accepted for the 1 s window and documented. If writes keep failing, the Off stays unsaved as long as they fail: `settings_not_saved` (or `reset_stalled` for a reset) is shown, and a power cut in that time restores the last stored mode, possibly Normal.
- **Installer, system and credentials: persist, then apply**, with one exception:
  - an installer **decrease**, meaning below the value currently accepted and running (not the stored value), is accepted and applied even if its write fails (re-review item 6). Nova raises an "installer configuration not saved" warning and retries the write every 1000 ms. The retry always writes the latest accepted value: `stage_installer` replaces a queued retry (and is refused with `Busy` while another staged installer job is pending), and one flash writer processes writes in order, so a later change supersedes a pending retry. After a power loss before a successful retry, the previous, higher stored maximum returns; this is documented;
  - increases (including commissioning), system and credentials changes: if the write fails, nothing changes and the API reports a storage error.
  - **One owner of the verdict** (config safety review): the manager owns the accepted value, whether it is saved, and whether a failed write is a decrease, compared with the accepted value when the write result is known. Its `Completion` (`InstallerStored`, `InstallerUnsaved`, `InstallerRefused`) carries the `InstallerTicket` of the staged job; a retry's completion carries no ticket and is never a request's result. The `m1-api-v1` applier (its D3) keeps only the generation counter, the commissioning flag and the single submit path to the charger, adopts the verdict for its ticket without re-comparing, and is seeded at boot from `accepted_installer_max_ma()`. Unsaved decreases go through its submit path too.
- A failed user write is retried at the next deadline (≥ 1000 ms) with a "settings not saved" warning.
- **Flash stall:** a write or erase may stall both cores for up to a few hundred ms (Context). The RAPI link tolerates it: lost UART bytes become checksum or timeout failures that are retried, and the 10 s target TTL and 30 s heartbeat are much longer. Measured in group 6 (L2/L3). **Measured (m1-firmware-integration task 7.2 = 6.1 here; design D7 there: option A kept, reads parked).** L2 (esp-emu esp32s3, 600 s of 20 ms churn, dual and forced single, link polling and client commands): about 28,000 erases each, no call without a control turn, no fault, no restart, link never down, worst RAPI round trip 44 ms. esp-emu does not model cache faults, so "no IRAM placement needed" is L2 indicative. L3 (16 MB board, task 9.4): 600 erases, worst operation 53.9 ms, no core-1 fault. A store with garbage collection costs up to 18 write or erase calls; the largest read count measured is 69,228 parked read calls (an installer or user store collecting over a map full of user items; L1 and L2 agree; system and credentials collecting stores were not measured), 621 to 657 ms of emulated time at L2. An Off was stored ≤ 658 ms after its POST when its own store collected, and ≤ 720 ms after another record's collecting store began (L2, asserted upper bounds). Whether the 1000 ms Off bound above holds on silicon is open (D7 "As built (task 7.2)" there): flagged for safety review, not restated; task 9.4 there gates it on the classic ESP32. **Later, at L3 (owner reports, m1-firmware-integration 9.4, 2026-12-12 and 2026-12-13; D7 and D17 there):** the first runs on the 16 MB board froze core 0 about once per three settings stores because core 1 was stalled at an arbitrary instruction for each flash call; core 1 is now held in an IRAM spin (a flash call needs that IRAM placement on the classic chip, which the L2 reading above could not show), and with the read cache in the map adapter the "Off stored within 1000 ms" bound held on both boards (an Off stored about 0.6 s after its POST behind a collecting installer store, 200 ms flash churn for 120 s with a controller: no core-1 fault, no reset).

### D7. Secrets
- `Secret<N>`: its `Debug` prints `<redacted>`, it has no `Display` and no `Serialize` outside the persisted DTO, and it offers `expose()` for the Wi-Fi/MQTT client only.
- API views carry `wifi_psk_set: bool`, never the value. The PIN exists only as `PinRecord`.
- The Wi-Fi PSK and the MQTT password are stored readable (Nova must present them). Only flash encryption protects them, and it is out of v1 (spec §13.2). A physical flash read reveals them, as with upstream.

### D8. Factory reset and recovery
- `factory_reset()` first stores the user record with mode Off (the live settings, mode Off), then yields erases in this order: **installer, user, system, provisioning, credentials**, then the firmware restarts (coordinator decision 2026-12-08; the `provisioning` record, the installer's AP password, added by `m1-firmware-integration` D8 after owner Q1 of 2026-12-09, task 2.8 there). Every prefix of that sequence is safe under D4:
  - Off stored, installer still present → restarts commissioned, claimed and Off;
  - installer gone → fresh, gate closed;
  - credentials still present → still claimed;
  - credentials go last, so a cut never leaves "installer present, credentials absent" from a reset.
- Each step is retried every 1000 ms until it succeeds, never skipped. After 3 consecutive failures of one step the warning `reset_stalled` is raised for the API to report; the retries go on.
- Queued installer, system and credentials jobs end with a refused completion; staging is refused (`Resetting`) and settings observations are ignored until the restart.
- Before the reset, the API applies mode Off and waits for the controller to confirm it is not charging (`m1-api-v1` D3). While `is_resetting()`, the API refuses user commands as busy.
- Physical recovery in M1 (also the way out of "recovery required"): erase `nvs` over USB (`espflash erase-region 0x9000 0x5000`). The GPIO0 gesture comes in M4.

**Charging on these paths:**
- An unreadable installer record → gate closed → pause.
- An unreadable or absent user record on a commissioned unit → Off → pause.
- Recovery required → charging continues under the stored limits; only installer access is blocked.
- None of these paths sends `$FE` or `$SB` (a sleeping controller stays asleep, charge-control Q1), and none can exceed the controller's own maximum (min-combined).

### D9. Wall clock and SNTP (`config::clock`)
- **Codec.** `sntp_request(nonce: [u8;8]) -> [u8;48]` builds a request with version 4, mode 3, and the transmit timestamp set to a random nonce (RFC 4330 §6). `parse_reply(&[u8], nonce, sent_ms, recv_ms)` is total and accepts only when:
  - length ≥ 48 and mode = 4;
  - stratum is 1..=15, tested first (0 = kiss-o'-death, which ntpd and chrony send with leap indicator 3), then leap indicator ≠ 3;
  - the originate timestamp equals the nonce;
  - the transmit timestamp is non-zero;
  - the round trip is ≤ 5000 ms.
- Time = transmit time + round trip / 2. NTP era: a seconds value below the build epoch's NTP value is read as era 1, so the code is correct past 2036-02-07.
- **Era window:** the era rule maps NTP seconds of 1900-1909 to 2036-2046, inside the 20-year window. Such a value needs the right nonce and is bounded as below: it can only extend a lowering limit, all caps still apply, and the hourly refresh and `clock_jump` correct it.
- **Plausibility:** accepted when `BUILD_UNIX_S ≤ t ≤ BUILD_UNIX_S + 20 years`. `BUILD_UNIX_S` is a firmware constant and never below 1767225600.
- **Set:** the clock is set after the first accepted sample of each boot (no RTC battery). Every accepted sample calls `set_wall_clock`. Active temporary limits follow their monotonic image (charge-control D7).
- **Jumps after the first sync** (review follow-up): they are not bounded, because a sample needs the nonce, so only an on-path attacker can forge one. Their effect is limited to when a *new* temporary limit ends and to the `until_unix_s` stored for a restart. A plausible but wrong clock could therefore shift when a restored temporary limit ends. Every cap still applies (never above the installer maximum), and charge-control D7 drops at the restart a restored temporary limit whose clamped value is above the clamped permanent limit (a boost), so a wrong clock can only extend a lowering limit, never carry a raised one across a restart. The dropped boost is stored 30000 ms later as a change of limits only (D6). A step above 60 s raises a `clock_jump` warning and is counted.
- Status for clients: `unset` or `synced { last_sync_age_s }`.
- **Schedule** (firmware, testable sans-IO): query at network up, retry after 30 s doubling to 300 s until the first success, then every 3600 s; a kiss-o'-death waits 3600 s.
- Rejected: the `sntpc` crate (its documented reply check covers only a zero timestamp, unverified beyond docs.rs; we fuzz our own 100 lines).

## Failure modes

| Failure | Behaviour |
|---|---|
| Power loss during a write | backend atomic; else CRC → D4 unreadable (safe side) |
| Power loss during a factory reset | every prefix of the D8 sequence is safe: Off once its user record is stored, gate closed once the installer record is erased; never "commissioned and unclaimed" |
| Factory reset step keeps failing | retried every 1000 ms, never skipped; `reset_stalled` after 3 failures in a row |
| Power loss during commissioning | user written first; re-commissioning repeats it |
| Bit rot in a record | CRC → D4 unreadable, warning; credentials → recovery required |
| Record from a newer Nova (downgrade) | unreadable; credentials → recovery required |
| Write fails | user: retried every second, warning, RAM value in force; installer decrease: as below; others: refused, nothing applied |
| Writes keep failing (worn or faulty flash) | Off (user or reset) stays unsaved and is retried every second; `settings_not_saved` or `reset_stalled` shown; a power cut restores the last stored mode, possibly Normal: the "Off lost only within 1 s" bound holds only while writes succeed |
| Power loss within the coalescing window | older user setting returns (≤ 30 s for limits, ≤ 1 s for Off, ≤ 10 s for Normal under toggling), bounded by every cap |
| Installer decrease, flash write fails | accepted unsaved and applied through the `m1-api-v1` applier, warning; the retry writes the latest accepted value, superseded by any later change; a power loss before success brings back the older stored maximum |
| Hostile write flood | user writes coalesced (D6); others need an installer session |
| No SNTP | clock unset: temporary limits refused, restored ones apply as the lower limit (charge-control D7) |
| Spoofed or implausible SNTP reply | nonce, mode and stratum checks; plausibility window; ignored and counted |
| Clock step after the first sync | `set_wall_clock` again; active limits unaffected; `clock_jump` warning above 60 s |
| Flash stall during erase | both cores may stall up to a few hundred ms; the RAPI link retries; measured (L2/L3) |
| Nova restart | config reloaded; the value reference restarts from the loaded record; clock unset |

## Risks / Trade-offs

- [The commissioning block (Q1): a unit migrated from upstream does not charge until the installer maximum is set] → one first-run step; the closed gate is shown.
- [Lost credentials on a commissioned unit need USB access] → deliberate: the alternative reopens the claim on the LAN.
- [A lost Off within 1 s of a power cut] → documented; it shrinks only with a synchronous write before the command is accepted, which would put flash latency on the command path.
- [`sequential-storage` power-fail claims are unverified] → the CRC envelope fails safe; power-cut test 6.3 (L3).
- [The Wi-Fi PSK is readable from flash] → same as upstream; flash encryption is a post-v1 evaluation.
- [SNTP-only time] → owner Q2.

## Migration Plan

New crate, no previous Nova data. Upstream data in `nvs` is ignored (unknown keys are not read), and the backend may reformat the partition (spec §21.7). Rollback = the previous Nova image; its records decode or fall back per D4.

## Owner questions

**Owner answers (2026-12-08):** Q1 = recommended (no charging until the installer sets the maximum). Q2 = recommended (SNTP only in M1).

**Owner decision (2026-12-08), Host names (`m1-api-v1` D9):** the system record gains `extra_host_names` (at most 4, rule in D3), edited through `PUT /api/v1/installer/system` and applied at restart. No name is taken from the DHCP lease (owner decision 2026-12-10, `m1-api-v1` D9): the router's name for Nova is one of these extra host names.

- **Q1. Fresh unit without installer configuration.** Recommended: **no charging until the installer sets the maximum current** (gate closed, first-run flow). Alternative: 6000 mA until commissioned. Safety review: safe.
- **Q2. Clock source when SNTP is unavailable.** Recommended: **SNTP only in M1**, so offline installs cannot use temporary limits. Alternative: an additive browser-time command while SNTP has never synced this boot. Safety review: safe.
