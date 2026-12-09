# Tasks

Agent routing: `esp-firmware-dev` for groups 1, 2.3, 4 and 5.1; `senior-dev` for 2.4, group 3 (except 3.2), 5.3–5.8 and group 6 (control turn, cross-core paths, reset and applier glue, supervision); `rust-dev` for 2.1, 2.2, 2.5 (host tool) and 3.2. Every implemented group gets a read-only code review (`senior-dev`) before its boxes are ticked. Host code tasks end with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green; firmware tasks with `firmware/esp32/build.sh release esp32` and `build.sh test esp32s3` green and under the size gate. L2 tests are pytest tests (or the named script) in `tests/l2/`, named after the spec scenario they check. A new firmware dependency needs a one-line justification in the task report (`no_std`? maintained? size impact). Levels: [L1] host, [L2] esp-emu chain, [L3] hardware (owner only; agents never tick L3), [review] a gate with no behaviour level.

## 0. Gates before implementation

- [ ] 0.1 Design review by a fresh `architect` (not the author) of `design.md` and the four spec deltas: coherence with plan M1 and the in-flight changes, one row per glue obligation line of `m1-api-v1/tasks.md` and `m1-config/tasks.md` mapped to its D section, missing cases, feasibility on the classic ESP32 (RAM, flash, latency); verify findings folded back and `openspec validate m1-firmware-integration --strict` passes [review]
- [ ] 0.2 Send `design.md` (D3–D5, D7–D10, failure modes) and the `firmware-runtime`, `config-storage` and `network` deltas to `safety-reviewer`; verify a recorded verdict OK, or FIX items folded back and validation still passing [review]
- [ ] 0.3 Record the owner answers to Q1 (AP password), Q2 (OTA outside this change) and Q3 (TLS on 4 MB) in `design.md` and plan M1; verify the plan text matches, and update specs and tasks where an answer differs from the recommendation [review]

## 1. Firmware crate and build

- [ ] 1.1 Create `firmware/esp32` (own workspace, pins of `spikes/fw-nostd/Cargo.toml`, features `esp32` default / `esp32s3` / `test-hooks`) from the modules kept in design D1, and add `firmware` to the host workspace `exclude`; verify release builds for `xtensa-esp32` and `xtensa-esp32s3`, `cargo test --workspace` unaffected, and `cargo test -p rapi --test unsafe_policy` scanning `firmware/esp32` (extend the test if it does not find it) [L1]
- [ ] 1.2 Write `firmware/esp32/build.sh <release|test> <esp32|esp32s3> [--nvs <image>]` (test = `test-hooks`; app image, merged image, size report; fail above 1,474,560 B; `release` refuses `test-hooks`) and a CI job building release esp32 and test esp32s3 that also checks the release ELF has no `debug_` route symbol; verify the job is green and fails on a release build forced with `test-hooks` (spec "Release build with hooks", "Oversized image" with a lowered bound) [L1]
- [ ] 1.3 Set `opt-level = 3` for `esp-radio` in both profiles (design D13 evidence); verify the release esp32 size before/after is recorded in design D14 and the station still joins in the L2 smoke [L1 size, L2 join]
- [ ] 1.4 Fix the spike's no-TLS build (`spikes/fw-nostd/src/http.rs` uses `tls::stats` without `cfg`); verify `spikes/fw-nostd/build.sh esp32 notls` builds and its size is in the commit message for the m0-foundations D6 record [L1]
- [ ] 1.5 `build.rs`: `NOVA_VERSION` (crate version + git hash) and `BUILD_UNIX_S` from `SOURCE_DATE_EPOCH` or the commit time, never below 1767225600; verify two builds of one commit embed the same values [L1]

## 2. Configuration storage

- [ ] 2.1 `crates/config`: `provisioning` record (key 5, `ap_psk: Secret`, 8..=63 printable ASCII, absent until staged, not erased by `factory_reset`, a read accessor and a stage call); verify tests `scenario_fresh_unit` (no record → absent), round trip, invalid bytes → absent with a warning, and a reset keeping it [L1]
- [ ] 2.2 `crates/config`: pure first-boot classifier of the `nvs` sectors (blank / upstream ESP-IDF NVS / other) with the page-header layout confirmed against the ESP-IDF docs (cite the URL and fields in the doc comment); verify tests `scenario_first_boot_after_switching_from_upstream` and `scenario_corrupted_nova_storage` with constructed fixtures, and a proptest over arbitrary sector bytes (no panic; random data never classified upstream in 10^5 cases) [L1]
- [ ] 2.3 Firmware flash owner (design D7, D8): partition table read at 0x8000, `nvs` located by subtype, one `FlashStorage` with `multicore_auto_park()`, ≥ 20 ms and one completed core-1 turn between two operations, `sequential-storage` map through `embassy-embedded-hal`'s adapter; verify it builds and that a test image on blank `nvs` logs a fresh unit (gate closed, unclaimed) [L2]
- [ ] 2.4 `config` task (design D5, D8): load before core 1 starts, `poll_write`/`done` loop, completions dispatched in order to `Applier::completed`, `InstallerAuth::completed` and the system PUT waiter, `observe_settings` on every published snapshot, `RESETTING` mirror, `erase_ordered()` → `factory_reset()` → restart request once `reset_complete()`; verify with an `nvs` image holding installer, user (Off) and credentials records that the image boots commissioned, Off and claimed (console log) [L2]
- [ ] 2.5 `tools/nova-nvs` (host binary) building an `nvs` partition image from record values, and the L2 fixture that merges it into the test image (provisioned for esp-emu's `myssid`/`mypassword`); verify an L1 round-trip test (tool output read back through the map and `ConfigManager::load`) and an L2 boot that joins esp-emu's access point [L1, L2]
- [ ] 2.6 L2 boot-state checks with `nvs` images: blank, upstream fixture, corrupted Nova data, and a partition table without `nvs`; verify the `config-storage` scenarios "First boot after switching from upstream", "Corrupted Nova storage", "No nvs partition" and "Repartitioned unit" (table with `nvs` moved) [L2]

## 3. Control core

- [ ] 3.1 Cross-core statics (design D3) and the core-1 `control` and `uart_rx` tasks (design D4), with `Charger` and `Applier` built from one `ConfigManager` state; verify against the relay log with `--strict --augment`: resync order of scenario 1, `$SB` only after a current-generation target, and on an injected `$AB` the target re-sent before `$GV` [L2]
- [ ] 3.2 `crates/evse-core`: `Charger::hold_local_resume(held)` refusing a button resume while held (a pause press still pauses), with an event; verify `scenario_button_press_during_a_reset` (no `$FE` frame) and a proptest that no `$FE` is emitted while held whatever the input sequence [L1]
- [ ] 3.3 Core-1 progress counter and stack high-water logged every 10 s; verify after scenario 1 that the core-1 high-water is ≤ 50 % of its 8 KB stack and the counter advances [L2]

## 4. Network

- [ ] 4.1 `wifi` task (design D10): station from the `system` record with backoff ≤ 10 s, AP fallback after 60 s, AP only without SSID, WPA2 password from the `provisioning` record (generated after the radio starts, staged, written to the console UART outside `log`); verify the `network` scenarios "Fresh unit" and "Owner's network gone" (an `nvs` image with an unknown SSID) and "Password stays private" (password absent from `/debug/log` and every route) [L2; AP join L3]
- [ ] 4.2 DHCP: `dhcpv4-hostname` with the stored hostname, and the vendored embassy-net option 15 patch through `[patch.crates-io]` feeding `guard::accept_dhcp_domain` with the whole options area of each ACK, cleared on expiry, loss and disconnect; offer the patch upstream (link in the report); verify the L2 log shows the domain or `none` per lease and record whether esp-emu's DHCP sends option 15. If the patch slips, ship `dhcp_domain` null and say so [L2; router L3]
- [ ] 4.3 mDNS responder on the station stack (`<hostname>.local`, `_http._tcp` 80); verify it starts after the address at L2, resolution on a LAN is L3 (9.5) [L2 start, L3]
- [ ] 4.4 `sntp` task (design D11) driving `SntpClient` with DNS resolution and `WALL_CLOCK` handoff carrying the monotonic receive time; verify against a host SNTP server reached through the esp-emu gateway the `network` SNTP scenarios and `m1-config` 6.4 (good reply, wrong nonce, stratum 0, LI 3; status and backoff), then tick `m1-config` 6.4 [L2]
- [ ] 4.5 RNG (design D13): `TrngSource` kept alive, draws refused before the radio has started; verify by the L2 log order that the radio starts before the first token, salt, nonce or AP password is drawn [L2]

## 5. HTTP server and API binding

- [ ] 5.1 picoserve server (design D12): 7 station and 2 AP connection tasks, timeouts 5 s / 1 s / 5 s / 2 s, bounded copy into `api::Request`, `guard`/`route`/`render` with the per-request `HostPolicy` view; verify at L2 that `/api/v1/info` and `/api/v1/state` answer, a 2000-byte body gets 413 and a foreign Host 403 [L2]
- [ ] 5.2 `test-hooks` routes (design D13): stall ≤ 8000 ms, hang, panic, flash-churn, stats (worst RAPI gap and round trip, stacks, heap, longest flash op), log ring; verify each route works on the test image and answers 404 on a release image run under esp-emu (spec "Hook route on a release image") [L2]
- [ ] 5.3 Command path (design D5): `Slots`, `CMD`, `REPLY_WAKE`, `finish()` as the only renderer; verify spec scenarios "Prompt reply", "Stalled control loop" (504, then the mode unchanged after the stall) and "Cancelled requests" [L2]
- [ ] 5.4 Measure the cross-core wake latency over 1000 commands (submit to answer, and core-1 apply to core-0 wake); if p99 > 50 ms add the 20 ms `is_done()` poll; verify the figures and the choice are recorded in design D5 [L2]
- [ ] 5.5 Installer path (design D5): PUT lock, `APPLIER` lock, `installer_submit` task, depth-1 `DOORBELL`, system PUT; verify at L2 a commissioning PUT then a decrease: `$SC` at the new maximum within one control cycle, `GET /api/v1/installer/limits` agreeing with the applied current [L2]
- [ ] 5.6 Auth and PIN path (design D5): steps of 1000 iterations with a yield, every `Stage` reaching `stage_credentials` and back through `staged`, completions to `completed`, session tokens from the TRNG; verify at L2 claim → login → 6 wrong PINs → 429 with `Retry-After`, and that the worst RAPI gap during a login stays below 2000 ms (`/debug/stats`) [L2]
- [ ] 5.7 Factory reset and restart glue (design D5); verify at L2 a reset during a charge (`$FS`, then the erase, no `$FE` up to the restart, Nova back unclaimed with the gate closed) and a reset whose client stops reading during the 202 (the erase still runs and Nova restarts) [L2]
- [ ] 5.8 Event stream (design D6): `events` task, `Hub`, per-connection 500 ms timer; check whether picoserve's write timeout covers WebSocket frames and wrap each send in a 2 s timeout if not; verify spec scenarios "Stalled core seen by a WebSocket client" and "WebSocket client that never reads", and a 4th client getting 503 [L2]
- [ ] 5.9 Embedded assets (design D12): `build.rs` gzip table, placeholder `ui/index.html`, CSP, `no-cache` + `ETag` + 304, long `max-age` for hashed names; verify spec scenarios "UI shell", "Revalidation" and "Rebinding host on the UI" [L2]
- [ ] 5.10 Time bounds and connection budget; verify spec scenarios "Three WebSocket clients and a pause", "Slowloris on every connection" and "Zero-window reader of a reset answer" [L2]

## 6. Supervision

- [ ] 6.1 Watchdog (design D9): TIMG1 MWDT 5 s, fed every 1 s only while the core-1 counter advanced within 10 s; reset cause logged at boot; verify at L2 that the hang hook restarts Nova within 15 s and the link resyncs without a `$FS`, that an 8 s stall does not restart it, and record whether esp-emu models the TIMG watchdog (if not, this check is L3, 9.4) [L2 or L3]
- [ ] 6.2 Panic reset and the restart service (`RESTART`, wait ≤ 2000 ms for the flash op); verify spec scenarios "Panic" (panic hook) and "Installer restart during a settings write" (flash-churn running, record read back whole) [L2]
- [ ] 6.3 Image validity (design D9): mark the running slot valid after 30 s of healthy running through the flash owner; verify at L2 the log line and that `otadata` reads back valid after a restart; behaviour under the upstream bootloaders is L3 (9.6) [L2]

## 7. Budgets and measurements

- [ ] 7.1 Measure image size (release esp32, L1 build), free heap after start and its minimum, stack high-water of both cores and the static size of the connection tasks (from the map file) on the test image; verify the figures are recorded in design D14, the image is under the gate and free heap ≥ 80 KB (spec "Heap after start", L2-indicative) [L1 size, L2 RAM]
- [ ] 7.2 Run `m1-config` 6.1 with the flash-churn hook while the link polls: record per operation whether core 1 faulted, the longest pause and any IRAM need; decide design D7 option A or B and record it in this design and `m1-config` D6; verify the spec scenario "Back-to-back writes" [L2 indicative; L3 on ESP32]
- [ ] 7.3 Isolation under load: HTTP flood (20 req/s) and 3 WebSocket clients for 5 min during a charge; verify spec scenario "HTTP flood during a charge" from `/debug/stats` and the relay log (no missed pulse with `--augment`). "Station reconnect during a charge" is L2 only if esp-emu can drop its access point; else L3 (9.4) [L2]

## 8. L2 suite and CI

- [ ] 8.1 Scenarios 1–7 of addendum §4 as pytest tests (design D15 table), including Nova reboot through `--control-tcp` with records surviving (record whether esp-emu keeps flash across a reset) and the 10 s / 90 s cuts; verify all pass on the test image [L2]
- [ ] 8.2 `tests/l2/api_guard.sh` per `m1-api-v1` 8.3 (foreign Origin, rebinding and trailing-dot Host, an extra host name stored then accepted after restart, `<hostname>.<dhcp-domain>` if esp-emu sends option 15, look-alike media type, oversized body, 6 wrong PINs, foreign-Origin WS upgrade, 4th WS client); verify it exits 0, then tick `m1-api-v1` 8.3 [L2]
- [ ] 8.3 `m1-api-v1` 8.4: pause/resume flood at 10 Hz for 5 min, `$FE` counted at the relay; verify ≤ 5 `$FE` and no resume within 60 s of a sleep, then tick 8.4 [L2]
- [ ] 8.4 `m1-api-v1` 8.5: PUT 32000, stall, PUT 16000 from a second session, release; verify no `$SC 32 V` after the 16000 PUT was stored and that `GET /api/v1/installer/limits` and the applied current agree, then tick 8.5 [L2]
- [ ] 8.5 `m1-config` 6.2 smoke: flash-churn at 1 per 2 s for 10 min with the controller polled; verify no `Down`, no missed heartbeat at the relay, every failure recovered by a retry (spec "Erase storm during a charge", L2 smoke; L3 stays open) [L2]
- [ ] 8.6 CI: the PR job runs the L2 smoke of scenarios 1, 2, 3 and 6 on the test image; a nightly job runs the whole suite; the spike jobs move to manual dispatch; artefacts (emu log, relay log, `/debug/stats`, size report) uploaded; verify one green PR run and one green nightly run [L2]

## 9. Hardware checks (L3, owner only; bench controller and the 4 MB board, never the production EmonEVSE)

- [ ] 9.1 Early bench smoke as soon as group 3 lands: flash the release esp32 image by USB; verify it boots, core 1 runs the link, the resync frames appear on the console, and `$GS` polling continues for 10 min [L3]
- [ ] 9.2 First setup: join the AP with the console password, claim, log in, PUT the home Wi-Fi in `system`, restart; verify Nova joins the home network and the AP stops [L3]
- [ ] 9.3 Classic ESP32 budgets: free heap after start and during a login, stack high-water, image size; verify the D14 figures hold on silicon [L3]
- [ ] 9.4 Watchdog with the hang hook (test image), flash pause times (`m1-config` 6.1 on ESP32), station reconnect during a charge (access point power cycled); verify the D9 bounds and the `firmware-runtime` isolation scenarios [L3]
- [ ] 9.5 mDNS resolution and DHCP options 12/15 on the home router (with `m1-api-v1` 8.6); verify `<hostname>.local` and `<hostname>.<domain>` reach Nova [L3]
- [ ] 9.6 Upstream → Nova OTA switch on the 4 MB board: Nova boots, formats upstream NVS, marks its image valid, survives a reboot (with m0-foundations 5.5); verify the D9 and `config-storage` first-boot behaviour [L3]

## 10. Review and documentation

- [ ] 10.1 Send the diff of groups 2–6 (flash owner and first-boot rule, control turn, reset and applier glue, watchdog, AP) and the `evse-core`/`config` additions to `safety-reviewer`; verify verdict OK, or FIX items resolved [review]
- [ ] 10.2 Update `AGENTS.md` (commands: firmware build and size gate, `nova-nvs`, L2 suite), `tests/l2/README.md` and `firmware/esp32/README.md`; verify each documented command runs as written [L1]
- [ ] 10.3 In the consumed changes, tick the tasks verified here (`m1-api-v1` 8.3–8.5, `m1-config` 6.4 and the L2 part of 6.1/6.2) with their level, and mark their "firmware integration" follow-up lines as covered by this change; verify `openspec validate --strict` passes for each [L1]

## Workflow follow-up

- OTA change (owner Q2): installer-authenticated upload, Nova → upstream behind confirmation, L2 scenario 13, reusing the flash owner (D7) and the image-confirm path (D9).
- Web UI change: drops its bundle into `firmware/esp32/ui/`, adds the Wi-Fi scan endpoint to `api/openapi.yaml` and a scan request to the `wifi` task; FS override of the UI.
- M3: MQTT/HA task on core 0, commands through `Slots` with the reset-latch check, one more socket.
- M4 (owner Q1): the AP password on the LCD.
- Runtime decision (m0-foundations 6.2) after the bench: if ESP-IDF wins, rewrite `firmware/esp32` only; remove `spikes/` once recorded.
- Archive after 10.1 and the L3 reports of group 9.
