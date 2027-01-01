# L2 smoke: esp-emu UART1 <-> nova-rapi-relay <-> OpenEVSE_Emulator

`test_smoke_chain.py` proves the `$GV`/`$GS` round trip of a firmware image running in `esp-emu`
(L2 evidence only, not hardware). It starts, in order: a simulator container
(`ghcr.io/jeremypoulter/openevse_emulator:latest`, loopback port), `nova-rapi-relay --strict`, and
`esp-emu` with the image. It waits for the firmware's `rapi: <ms> RX $OK ...` log lines and the decoded
`$GV`/`$GS` replies, cross-checks the relay frame log, then stops everything (also on failure).
All ports are free ephemeral ones, so it can run next to other emulator sessions.

## Quick start: the firmware suite (`nova`)

```sh
source ~/.cargo/env && . ~/export-esp.sh             # Rust and the pinned Xtensa toolchain (builds only)
export PATH=$HOME/.local/bin:$PATH                   # esp-emu 1.5.0; Docker must run (simulator image)
L2_CHIP=esp32s3 tests/l2/ci-run.sh nova all          # build, pull the pinned simulator image, run the whole suite
L2_CHIP=esp32   tests/l2/ci-run.sh nova all          # classic chip: `emu` image, the 13 radio-free tests
tests/l2/ci-run.sh nova smoke-pr                     # scenarios 1, 2, 3 and 6 only (needs the images `build` made)
tests/l2/ci-run.sh nova smoke test_mqtt.py -x        # `smoke` forwards what follows to pytest (test ids, -k, -x): one file with the exports of the suite
tests/l2/api_guard.sh                                # the API guard checks on firmware/esp32/dist/nova-test-esp32s3.merged.bin
```

`ci-run.sh nova <build|pull|smoke|smoke-pr|all>` (and the manual `baseline`, below) is what every CI job runs (section "CI"). It creates `tests/l2/.venv` and
`tests/l2/artifacts/` (both gitignored), sets the switches below and never sets `NOVA_L2_SOAK`, `NOVA_L2_WEAR` or `NOVA_L2_R7_MAIN`, so the long
soaks and the R7 comparison skip. Python at least 3.11, `cargo` on `PATH` (`nova-nvs` images are built with `cargo run -p nova-nvs`), `curl` and `jq`
for `api_guard.sh`. Measured on 2026-12-14 (tree be6658f plus these docs): `L2_CHIP=esp32s3 ... all` 41 min including the builds; `L2_CHIP=esp32 ... all` 13 passed, 187 skipped (the radio tests skip there); `api_guard.sh` 35 checks, exit 0. Everything here is L2 (emulated chip and network, a simulated controller); none of it is hardware evidence.

## Run (the frozen M0 spikes and any other image)

```sh
cd tests/l2
python3 -m venv .venv && .venv/bin/pip install pytest      # once; Python >= 3.11 (relay needs it)
.venv/bin/pip install cryptography==46.0.3                 # once, for test_tls_*.py ("TLS tests" below) and test_mqtt_certificate.py
export PATH=$HOME/.local/bin:$PATH                         # esp-emu 1.5.0
.venv/bin/pytest -q                                        # ~7 s with a warm Docker cache
```

Needs `esp-emu` on PATH, Docker, and a merged flash image. Build the default one with
`cd spikes/fw-std && NOVA_WIFI_SSID=myssid NOVA_WIFI_PSK=mypassword NOVA_MQTT_HOST=10.0.2.1 ./build.sh esp32s3 tls`
(esp-emu's soft AP is `myssid`/`mypassword`, the gateway is 10.0.2.1; the smoke itself does not need Wi-Fi).
The test is skipped when the image, `esp-emu` or `docker` is missing.

## Environment

| Variable | Default | Meaning |
|---|---|---|
| `NOVA_L2_IMAGE` | `spikes/fw-std/dist/fw-std-esp32s3-tls.merged.bin` | merged flash image (bootloader + partition table + app). Pass another image (e.g. fw-nostd) to test it |
| `NOVA_L2_CHIP` | `esp32s3` if the file name contains it, else `esp32` | esp-emu `--chip` |
| `NOVA_L2_ELF` | unset | ELF for esp-emu backtraces |
| `NOVA_L2_WAIT` | `90` | seconds to wait for the replies |
| `NOVA_L2_SIM_IMAGE` | `ghcr.io/jeremypoulter/openevse_emulator:latest` | simulator image; CI pins it by digest (`...@sha256:...`) |
| `NOVA_L2_STRICT` | unset | `1`: a missing image, `esp-emu` or `docker` fails the test instead of skipping it (CI) |
| `NOVA_L2_HOLD_FOR_RELAY` | `1` | holds the chip in reset (`en low` on esp-emu `--control-tcp`) until the relay reports both sides connected, then releases it (`en high`): esp-emu discards UART1 TX while no client is attached, so a firmware that boots first loses its first RAPI frame (CI run 48231011018). `0` restores the old order |
| `NOVA_L2_RELAY_DELAY_S` | `0` | test knob: start the relay this many seconds late (reproduces the race with `NOVA_L2_HOLD_FOR_RELAY=0`) |
| `NOVA_L2_ARTIFACTS` | `tests/l2/artifacts/` (gitignored) | `emu.log`, `relay.log`, `heap.txt`, `emu-host.log` |
| `NOVA_L2_GV_DATA`, `NOVA_L2_GS_DATA` | regexes for the `$OK` payloads | the controller reply shapes |
| `NOVA_L2_GV_DECODED`, `NOVA_L2_GS_DECODED` | `rapi: version Ok(` / `rapi: status Ok(` | firmware log lines proving the reply was decoded (fw-std format; override for other images). The raw `rapi: <ms> TX\|RX <escaped>` line is the same in both spikes |
| `NOVA_L2_AUGMENT` | unset | `1`: the relay runs with `--augment` (emulated heartbeat, `$SV`, `$SB` boot lock, `$FF`; relay README) |
| `NOVA_L2_CONTROL` | unset | `1`: also run the control-core checks of firmware/esp32 (task 3.1, below) |
| `NOVA_L2_CONFIG` | unset | `1`: also run `test_config_storage.py` (nova-nvs images, task 2.4, below) |
| `NOVA_L2_HTTP`, `NOVA_L2_NETWORK`, `NOVA_L2_SNTP` | unset | `1`: run the HTTP/API tests (`test_http.py`, `test_commands.py`, `test_installer.py`, `test_reset.py`, `test_scenarios.py`, `test_controller_health.py`, `test_controller_settings.py`, `test_controller_restart.py`, `test_controller_faults.py`, `test_led.py`, `test_display.py`, `test_auth.py`, `test_input_token.py`, `test_events*.py`, `test_session_history.py`, `test_ota*.py` ...), `test_network.py`, `test_sntp.py`; set by `ci-run.sh nova`, esp32s3 only |
| `NOVA_L2_MQTT` | unset | `1`: run `test_mqtt.py`, `test_mqtt_state.py`, `test_mqtt_commands.py`, `test_mqtt_discovery.py`, `test_mqtt_certificate.py`, `test_vehicle.py`, `test_shedding.py` (load shedding, `artifacts/shedding/`), `test_restart_without_button.py`, `test_solar.py` (solar charging, `artifacts/solar/`), `test_http_inputs.py`, `test_http_inputs_load.py`, `test_vehicle_http.py` (readings over HTTP, "Files of the suite" below), `test_tls_client.py`, `test_tls_timing.py` and `test_tls_series.py` ("TLS tests" below), `test_download*.py` ("Update by download" below) and the MQTT test of `test_console_secrets.py` (a Mosquitto broker in Docker on the host, "MQTT tests" below); set by `ci-run.sh nova`, esp32s3 only |
| `NOVA_L2_TLS_STALL` | unset | `1`: also run the two cases of `test_tls_client.py` that need a `tap` in a network namespace ("TLS tests" below) and the one of `test_download_site.py` that needs other resolvers. Not set by `ci-run.sh` |
| `NOVA_L2_MQTT_IMAGE` | `eclipse-mosquitto@sha256:fa12172a...` (2.1.4) | the broker image, pinned by digest in `ci-run.sh` and `mqtt_support.py`; `ci-run.sh nova pull` pulls it |
| `NOVA_L2_MQTT_SOAK_S` | `600` | the length of the manual 10 minute soak (shorter only with `NOVA_L2_TRIAL=1`); `ci-run.sh` does not set it |
| `NOVA_L2_RUN_ID` | set by `ci-run.sh` | the id that labels the broker containers of one `ci-run.sh` run, so its exit trap removes only its own |
| `NOVA_L2_SOAK`, `NOVA_L2_WEAR` | unset | `1`: the manual long soaks (below, "Long soaks"). Never set by `ci-run.sh` or a workflow; `check-no-soak.sh` fails CI if one does |
| `NOVA_L2_SINGLE_IMAGE`, `NOVA_L2_RELEASE_IMAGE`, `NOVA_L2_GATED_IMAGE`, `NOVA_L2_FAIL_BOOT_IMAGE`, `NOVA_L2_NO_AP_PAGE_IMAGE` | set by `ci-run.sh nova` | the other `test`/`release` images `ci-run.sh nova build` sets aside (single-core, hook-gated, `--fail-boot 10`, `force-ap-no-page`, release) for `test_hooks.py`, `test_auth.py` and `test_image_validity.py` |
| `NOVA_L2_OTA_A`, `_B`, `_FAIL_10`, `_FAIL_0_5`, `_FAIL_EARLY`, `NOVA_L2_FOREIGN` | set by `ci-run.sh nova` (esp32s3 `test`) | the images of the `test_ota*.py` files ("OTA tests" below); same as their defaults under `dist/` |
| `NOVA_L2_OLDER_APP` | set by `ci-run.sh nova` (esp32s3 `test`) | the older image of the downgrade test of `test_ota_handover.py` (suffix `m`, built with `--features no-handover-note`): see "The older image" below |
| `NOVA_L2_R7_MAIN`, `NOVA_L2_BASE_MERGED`, `NOVA_L2_BASE_APP` | unset (manual only) | `1`: the one-off R7 comparison with `main` of `test_stream_heap.py` (below); the two paths default to the image of `ci-run.sh nova baseline` in `dist/`. Never set by `ci-run.sh` or a workflow; `check-no-soak.sh` fails CI if one does |
| `NOVA_L2_R7_RUNS`, `NOVA_L2_OFF_RUNS` | 12, 10 | runs of the R7 comparison per image and of the held-Off bound (`test_scenario_off_during_a_held_update_with_a_starved_cache`) |

The classic ESP32 image works the same way: `NOVA_L2_IMAGE=.../fw-std-esp32-tls.merged.bin`.

## fw-nostd image

```sh
cd spikes/fw-nostd && . ~/export-esp.sh
NOVA_WIFI_SSID=myssid NOVA_WIFI_PSK=mypassword NOVA_MQTT_HOST=10.0.2.1 ./build.sh esp32s3 tls
cd ../../tests/l2
NOVA_L2_IMAGE=$PWD/../../spikes/fw-nostd/dist/fw-nostd-esp32s3-tls.merged.bin NOVA_L2_CHIP=esp32s3 \
  NOVA_L2_GV_DECODED='rapi: GV ' NOVA_L2_GS_DECODED='rapi: GS ' .venv/bin/pytest -q
```

### fw-nostd on the classic ESP32 (experiment)

`L2_CHIP=esp32 L2_TLS=tls L2_BUILD_ARGS='--features emu-console-uart0,emu-poll-rx' tests/l2/ci-run.sh fw-nostd all`
passes the smoke at L2 (see `spikes/fw-nostd/README.md` for why the two emulator-only features are needed).
Not run in CI.

## firmware/esp32 images (`nova`)

`tests/l2/ci-run.sh nova <build|pull|smoke|smoke-pr|all>` builds `firmware/esp32` with `build.sh` and runs the same
smoke on it: `L2_CHIP=esp32s3` (default) uses the `test` image, `L2_CHIP=esp32` the `emu` image (esp-emu only,
never flashed; its console prints `~` for every `$`). `L2_KIND` overrides the kind, `L2_NVS=<image>` merges an
`nvs` image. Extra checks switched on by the script: `test_scenario_station_joins_the_emulated_access_point`
(esp32s3 only: `NOVA_L2_STA_JOIN`, the station gets a 10.0.2.x lease) and
`test_scenario_emulator_console_carries_a_rapi_frame` (emu image: `NOVA_L2_NO_DOLLAR`, raw frames logged with
`~`, no `$` in any firmware line). The `$OK` regex of the smoke accepts `~` only when `NOVA_L2_NO_DOLLAR` is set. On the classic chip esp-emu 1.5.0 never returns from the Wi-Fi controller setup
(the `fw-nostd` spike stops at the same point), so the join check is esp32s3 only.

For `nova` the script also sets `NOVA_L2_CONFIG=1`: `test_config_storage.py` (task 2.4) writes `tools/nova-nvs` images into copies of the merged image (`cargo run -p nova-nvs`, so `cargo` must be on PATH) and boots them in esp-emu alone: `test_scenario_commissioned_unit_boots_off_and_claimed` and, esp32s3 only (on the classic chip the config task never runs under esp-emu), `test_scenario_user_record_stored_at_run_time_and_read_back` (two boots, `--save-state`). Logs in `artifacts/config/`. `test_scenario_unit_with_eight_topics_is_not_rewritten` (`m5-overrun-signal` 6.5, esp32s3 only) boots an MQTT record with eight topics and compares the `nvs` partition after 45 s.

`test_boot_state.py` (task 2.6, same switch, helpers in `nvs_support.py`) boots an `nvs` partition of each kind and, with `--save-state` (esp-emu writes the final flash back over the image copy), compares the flash before and after: every byte outside `nvs` and `otadata` (the bootloader rewrites that one) must be unchanged. Tests: `test_scenario_blank_nvs_boots_as_a_fresh_unit`, `test_scenario_first_boot_after_switching_from_upstream` (a generated ESP-IDF NVS fixture, formatted before core 1 starts, second boot not formatted again), `test_scenario_format_cut_short`, `test_scenario_corrupted_nova_storage` (a nova-nvs image with one byte written in a page that must be blank: read-only, every record unreadable, `pin=RecoveryRequired`, partition bytes identical), `test_scenario_unknown_nvs_data_is_never_formatted`, `test_scenario_no_nvs_partition` and `test_scenario_repartitioned_unit` (the table rewritten in the copy, MD5 entry included, a decoy image at the old offset that must be neither read nor written), all on both chips, and `test_scenario_commands_on_corrupted_storage` (esp32s3 only: the boot-time Off is refused by the read-only map, `UserFailed`, bytes unchanged). Not testable before group 5: the mode command over HTTP, the `settings_not_saved` warning in the API. Logs in `artifacts/boot-state/`.

`test_network.py` (task 4.1, `NOVA_L2_NETWORK=1`, set by `ci-run.sh nova`, esp32s3 only: on the classic chip esp-emu never returns from `WifiController::new`) boots `nvs` images and reads the `wifi` task's log; esp-emu's station joins the firmware's own access point with `--wifi-fw-ap-password`, so the password in force is checked by joining with it (`AP client joined`) and by failing to join with a wrong or no password. Tests: `test_scenario_fresh_unit`, `test_scenario_unit_switched_from_upstream_by_ota`, `test_scenario_custom_ap_password` (password through stdin to `nova-nvs`), `test_scenario_owners_network_gone` (about 135 s: backoff, the access point at 60 s, one attempt per 60 s once a client has joined), `test_scenario_station_joins_the_emulated_access_point_from_the_nvs_fixture` (`--fixture l2`, task 2.5), `test_scenario_hostname_sent_in_the_lease_request` (task 4.2: two units that differ only by their stored hostname each get a lease, and their DHCP DISCOVER and REQUEST frames, from esp-emu's `WiFi TX DMA` trace under `RUST_LOG=esp_emu::mem::bus=trace`, differ in length by exactly the hostname length difference; esp-emu's DHCP server logs no options), `test_scenario_access_point_on_corrupted_storage` (task 2.6 carry-over: the `_corrupted_image` of `test_boot_state.py`, default password, nothing written) and `test_scenario_password_stays_private` (no password in any console log; the HTTP half is a skipped placeholder until group 5). The access point stopping when the station connects is L1 only (`crates/config/tests/wifi.rs`): esp-emu's own access point cannot be made to appear late. mDNS (task 4.3): `test_scenario_name_lookup_responder_starts_after_the_address` (the responder logs `mdns: announcing <hostname>.local at <station address>`; none on the access point only or an unknown SSID) and `test_scenario_name_lookup` (the host joins 224.0.0.251:5353, sends an A query for the hostname and the `_http._tcp` browse query through esp-emu's mDNS relay and parses the firmware's answers: A at the lease, PTR, SRV on port 80, TXT; skipped when the host cannot join the group, failed under `NOVA_L2_STRICT=1`; esp-emu's console is block-buffered into a file, so the test cannot gate on the log). A resolver on a real LAN is L3 (9.5). Logs in `artifacts/network/`.

`test_image_validity.py` (task 6.3, same `NOVA_L2_CONFIG=1` switch, esp32s3 only: the `config` task never runs on the emu image; helpers of `nvs_support.py`) seeds `otadata` with the entry an OTA switch under a rollback-capable bootloader leaves (sequence 1 = `ota_0`, `PendingVerify`, CRC 0x4743989A), boots with `--save-state` and reads `otadata` back from the saved flash. Tests: `test_scenario_first_start_after_an_ota_switch` (the mark line at about 31 s, state `Valid` with sequence and CRC unchanged, the other sector and every byte outside `otadata` and `nvs` untouched, main stack high-water under 24 KB after the mark, and a second boot of the saved flash that reads `Valid` and writes nothing), `test_scenario_state_that_needs_no_confirmation_is_left_alone` (state undefined), `test_scenario_blank_otadata_is_never_marked` (the emulated bootloader writes its own valid entry, the image writes nothing), `test_scenario_selected_slot_that_is_not_running_is_not_marked` (sequence 2 selects `ota_1`, pending), `test_scenario_torn_inactive_entry_is_ignored`, `test_scenario_image_that_cannot_read_its_configuration` (a corrupted map: no mark after 45 s) and `test_scenario_image_with_an_unreadable_record` (one damaged record on a writable map: no mark), `test_scenario_update_on_a_unit_that_was_not_converted` (`fixtures/nvs-old-formats.bin`, every record in a format before 0x80, over the access point: no charge, no login, no first PIN, an Off reported as not saved, `nvs` byte-identical, no mark, then the previous slot); every no-write case checks `otadata` byte-identical. The upstream bootloaders and the classic chip's booted-partition read (task 9.6) are L3. Logs in `artifacts/image-validity/`.

`test_http.py` (task 5.1, `NOVA_L2_HTTP=1`, set by `ci-run.sh nova`, esp32s3 only) reaches the firmware's HTTP server (port 80) from the host through esp-emu's `hostfwd=tcp:127.0.0.1:PORT-:80`: on the station network (guest 10.0.2.2) and, with `--wifi-fw-ap-password`, over the firmware's own access point (a lease from its DHCP server, then 192.168.4.1; new forwarded connections then use the AP). It checks `/api/v1/info` and `/api/v1/state`, the 413, 403 and duplicate-header refusals, the time bounds, and that the AP password is in no body. The 4-lease cap, real phones and the classic chip's radio stay L3.

`test_assets.py` (task 5.9, same switch and fixtures as `test_http.py`, own unit and logs in `artifacts/assets/`) checks the embedded UI over the same `hostfwd` path: "UI shell" (200, gzip body equal to `firmware/esp32/ui/index.html`, `frame-ancestors 'none'`, `no-cache`, ETag = hash of the bytes sent), "Revalidation" (304 with no body for the ETag, `W/`, a list and `*`, the connection still usable after it, a full 200 for any other value) and "Rebinding host on the UI" (403 `origin_rejected` before the validator is looked at). A real browser's cache and CSP enforcement are not exercised.

`test_sntp.py` (tasks 4.4 and 4.5, `NOVA_L2_SNTP=1`, set by `ci-run.sh nova`, esp32s3 only like `test_network.py`) boots the `--fixture l2` station with the SNTP server `10.0.2.1`, esp-emu's gateway: user-mode networking redirects traffic to the gateway address to 127.0.0.1 on the host, where `sntp_server.py` answers according to a script (`good`, `wrong_nonce`, `kod` = stratum 0, `li3`, `old_time`, `silent`). esp-emu's DNS forwarder only relays to the host's resolvers, so no name can be made to resolve to the gateway: the stored server is the IPv4 literal (allowed by `validate::check_sntp_server`) and the DNS path is the optional `test_scenario_real_server_through_dns` (`pool.ntp.org` through the internet, an image built without `NOVA_SNTP_PORT`, `NOVA_L2_SNTP_REAL_IMAGE=<merged image>`; not run in CI). Port 123 is privileged, so `ci-run.sh` builds the test and emu images with `NOVA_SNTP_PORT=12123` (honoured by `test-hooks` images only; release is always 123) and the responder listens on `NOVA_L2_SNTP_PORT` (12123). Tests: `test_scenario_first_sync_after_network_up`, `test_scenario_wrong_nonce_from_a_local_server`, `test_scenario_kiss_o_death`, `test_scenario_unsynchronised_server`, `test_scenario_time_in_1970`, `test_scenario_server_unreachable` (queries at 0, 30 and 90 s, about 100 s; `NOVA_L2_SNTP_FULL=1` adds `test_scenario_server_unreachable_full_schedule`, 0, 30, 90, 210, 450 s and the 300 s cap, about 8 minutes because esp-emu runs in real time), `test_scenario_empty_server_disables_sntp` and `test_scenario_random_draws_wait_for_the_radio` (task 4.5: the log order TRNG source, refused probe, radio started, first seed, first nonce, first query). Logs in `artifacts/sntp/`.

`test_hooks.py` (task 5.2, `NOVA_L2_HTTP=1`, esp32s3 only) drives the `test-hooks` routes of the `test` image through esp-emu's `hostfwd`: the guard on every route, request bodies, `/debug/stats`, `/debug/rng`, `/debug/log` (the console ring of `m1-debug-console` task 4.1, paged with `?after=<next>`), flash churn, config delay, stall, hang, both injected link deadlines (the `stuck` branch and the zero-wait cap, read from `stuck_turns`, `zero_wait_caps` and the one log line each) and the panic reset, in both core layouts: the `unit` fixture runs every test twice, on `NOVA_L2_IMAGE` (dual) and on `NOVA_L2_SINGLE_IMAGE` (`build.sh test esp32s3 -- --features force-single-core`). `NOVA_L2_RELEASE_IMAGE` is the release image for "Hook route on a release image" (every hook route 404). `ci-run.sh nova build` builds and sets aside both on esp32s3; times are the guest's `uptime_ms`. `test_smoke_chain.py::test_scenario_rapi_figures_over_a_live_chain` reads the worst RAPI gap and round trip against the simulator.

Debug overrides of the setup-network tests (`m1-setup-network` group 4, `test` image only, esp32s3, `join_support.py` wraps them):
- `POST /debug/join-restart-delay {"s":5..=300}` sets the unattended restart that follows a join made through the access point (300 s on release). It applies only to restarts armed after it, so the tests set it **before** the join; join numbers start again at 1 after a restart.
- `POST /debug/config-delay {"ms"}` (an existing hook, reused) makes the `config` task wait before each snapshot observation. `test_setup_restart.py` sets 25,000 ms right after a join, so an Off sent about 1 s before the deadline is stored 15 s after it, above the 10 s cut of `restart::request()`: with a short delay the wait's phase is invisible and the two restarts cannot be told apart.
- `GET /debug/stats`: `captive.http` (redirects chosen) and `captive.dns` (DNS answers built) since boot, never reset: tests compare a before and an after; `join.stage_worst_us` (longest join staging critical section, 54 us on esp-emu, indicative only); `uptime_ms` is the clock the restart tests aim at.
- Known L2 limits, carried to L3: DNS over the access point (esp-emu's UDP forward reaches the station stack only); the DNS-through-the-station-forward check (`test_smoke_no_dns_answer_through_the_station_forward`) is a smoke check, a dead forward gives the same silence; the station forward of a unit whose access point is still up does not exist (esp-emu sends new TCP connections through the access point then), so "access point address through the station" with the access point kept is task 7.7 (d); the stale-lease discrimination between two networks (S6) is L1 and L3, L2 checks only the order started, link down, link up, joined (esp-emu has one network); timings of a real router (`FourWayHandshakeTimeout`) are L3.

Supervision (task 6.1, design D9): esp-emu models the TIMG0 watchdog (`MWDT0 (TIMG0) watchdog expired: System reset, reason 0x07` in its log). `test_hooks.py::test_scenario_control_core_hangs` checks the watchdog restart after the hang hook in both layouts from the supervisor's `watchdog: no control turn ... not fed for ...` lines and the next boot's `reset cause: 7` (guest time), the 8 s stall test checks that no restart happens, and `test_scenario_panic` reads `reset cause: 3`. `test_supervision.py` (`NOVA_L2_HTTP=1`, `NOVA_L2_CONTROL=1`, esp32s3 only, logs in `artifacts/supervision/`) hangs the control turn during a charge on the chain of `test_reset.chain_unit`, once per layout: the link resyncs without a `$FS` and the charge goes on. The restart scenarios of task 6.2 are in `test_reset.py`, read from the restart's `settled` line, with `test_restart_hold_by_a_wedged_reset_is_capped_at_60_s` (the `config-delay` hook at 120 s wedges the `config` task; the factory reset's hold on a restart ends after 60 s).

Isolation under load (task 7.3, `firmware-runtime` "HTTP flood during a charge" and, forced single, "Single-core layout on a chip with the errata"): `test_isolation.py` (`NOVA_L2_SOAK=1` on top of `NOVA_L2_HTTP=1`, `NOVA_L2_CONTROL=1`; esp32s3 only; logs and `figures.json` in `artifacts/isolation/<layout>/`) floods a charging unit of `test_reset.chain_unit` with 20 requests per second and 3 WebSocket sessions for 300 s of the guest's clock, once per layout, and reads the worst time inside `Slots::run` (< 1 ms), the worst snapshot age at serve time (<= 1000 ms), the worst RAPI gap (< 2000 ms), stuck turns and the relay's pulses and heartbeat expiry from `/debug/stats` and the relay. It is a manual local soak of about 6 minutes of host time per layout, excluded from every CI job (owner decision 2026-12-11): no workflow and not `tests/l2/ci-run.sh` sets `NOVA_L2_SOAK`, so it skips there. Run it by hand with the images `ci-run.sh nova build` sets aside (`NOVA_L2_SOAK=1 NOVA_L2_HTTP=1 NOVA_L2_CONTROL=1 NOVA_L2_AUGMENT=1 NOVA_L2_IMAGE=... NOVA_L2_SINGLE_IMAGE=... pytest test_isolation.py`); `NOVA_L2_FLOOD_S` with `NOVA_L2_TRIAL=1` shortens it for a trial of the code path (a shortened run without the trial flag fails). "Station reconnect during a charge" has no L2 test: esp-emu has no control to drop or power-cycle its access point (HOST-INTERFACES.md), so it is L3 with task 9.4.

Flash churn and wear (task 7.2): `test_flash_churn.py` (esp32s3 only; logs and `figures.txt` in `artifacts/flash-churn/`). The Off-latency bounds, the image mark and back-to-back writes run with the usual flags (`NOVA_L2_HTTP=1`, `NOVA_L2_CONTROL=1`, `NOVA_L2_CONFIG=1`). The 600 s churn per core layout is a manual local soak like `test_isolation.py`: it also needs `NOVA_L2_SOAK=1` (`NOVA_L2_CHURN_S` sets its length). The wear run (about 85 min) needs `NOVA_L2_WEAR=1`. Neither flag is set by any workflow or by `ci-run.sh`.

`test_events.py` (task 5.8, `NOVA_L2_HTTP=1`, esp32s3 only, own unit and logs in `artifacts/events/`) opens `/api/v1/events` with a small standard-library WebSocket client (`ws_client.py`): the first message is a state, 426 without an upgrade and 403 for a foreign Host or Origin, a fifth client gets 503 `too_many_clients` while the four others still answer pings (and the free heap with 0, 1 and 4 clients goes to `heap.json`), a 126 B client frame closes with 1009, on an access-point-only unit (its own esp-emu run, as in `test_http.py`) a second upgrade through the access point gets 503 while a pause through it is answered (`heap-ap.json`), and the 2 s write deadline cuts a client that never reads and one that drips its window open while it keeps sending frames. esp-emu's `hostfwd` buffers megabytes a host client has not read, so those two make Nova write fast (pings back to back) and read the miss and the message start from the guest log. `test_events_chain.py` (same task, also `NOVA_L2_STA_JOIN`, docker and the relay) reuses the `chain` fixture of `test_smoke_chain.py` with its own `artifacts/events-chain/`: with the link up, a stall of the control turn shows over the stream as a state with status `unknown` and stale measurements, rendered on a snapshot at most 2500 ms old (guest log, test images only).

`test_auth.py` (task 5.6, `NOVA_L2_HTTP=1`, esp32s3 only) claims an unclaimed `test` image, logs in, changes the PIN, logs out and locks the login with 5 wrong PINs (429 with `Retry-After`), and checks the console log holds no PIN or token; on `NOVA_L2_GATED_IMAGE` (`build.sh test esp32s3 -- --features force-hook-gate`, set aside by `ci-run.sh nova build`) every `/debug/*` route answers 409 before the claim, 401 without a session and is served with one, and stays behind it with the ten settings pages open. `test_smoke_chain.py::test_scenario_login_keeps_the_rapi_link_on_time` reads the worst RAPI gap over a claim and five logins.

`test_ap_memory.py` (change `m6-ap-memory`, `NOVA_L2_NETWORK=1`, esp32s3 only, logs and `figures.json` in `artifacts/ap-memory/`) checks the memory of the access point's services (three HTTP connections, DHCP, DNS), which is taken when the access point starts (here from the board's button, beside a connected station) and given back when it stops: what `/debug/stats` `ap.held` shows and the free heap gains, ten starts and stops, an event stream open through the access point when it stops, a restart of the access point while that stream is open (three connections served at once afterwards), memory short at the start (`/debug/heap-leave` with `ms`: nothing resets, one warning for each service, all served within 2 s of the release), and the access point started after a lost network or beside a connected station with MQTT and two pages. The name server is not reached through the access point at L2.

`test_ap_password.py` (task 5.11, `NOVA_L2_HTTP=1`, esp32s3 only, logs in `artifacts/ap-password/`) runs spec "Custom AP password" through the route: on a claimed unit with no stored network, over its access point (esp-emu's station joined with `openevse`), 401 without a session, 422 for 7 characters, then `PUT /api/v1/installer/ap-password` 200 with the `provisioning` record already in flash (`read-region`, compared by `nova-nvs inspect --secrets -` without printing it), the warning `ap_password_default` until the restart; after `POST /api/v1/installer/restart` the station that knows only the default no longer joins, and the dumped `nvs` booted with a station that knows the new password joins and reports no warning.

MQTT tests (change `m2-mqtt-client`, group 6; `NOVA_L2_MQTT=1` on top of `NOVA_L2_HTTP`, `NOVA_L2_CONTROL`, `NOVA_L2_AUGMENT`; esp32s3 only; logs and `figures.txt` in `artifacts/mqtt/`). The broker is `eclipse-mosquitto` 2.1.4, pinned by digest (resolved 2026-12-19: `docker pull eclipse-mosquitto:2`, `docker image inspect --format '{{index .RepoDigests 0}}'`). `mqtt_support.py` starts one container per test (`Broker`: own port on 127.0.0.1, own retained messages, optional password file, `stop()` and `resume()` for a broker restart, its log with Docker's time stamps), publishes with `docker exec mosquitto_pub` (`publish`, `Feeder` for a steady rate) and observes with `docker exec mosquitto_sub` (`Subscriber`: message, retain flag, host receive time). The unit reaches it at `10.0.2.1:<port>`, esp-emu's gateway, which user-mode networking carries to 127.0.0.1 of the host (the port is part of the stored settings, so every test uses its own). `nvs_args(broker)` gives the `nova-nvs provision --mqtt-*` arguments and the password for stdin (`--secrets -`) of a unit that connects at boot; `settings(broker, **over)` is a whole document of settings; `put` stores it through `PUT installer/mqtt` (broker) and `PUT installer/measurements` (topics, "use retained values"), sending the parts that change, and retries the 409 `image_not_confirmed` of the first 31 s. Readings are read from `GET installer/measurements` (`readings_of`), the connection and its status from `GET installer/mqtt` (`get`, `status_of`). Every stored PUT starts a new session: when both parts change, the session to wait for is the one of the last PUT. After a `put` to a connected unit, wait for the new session's `online` at an observer, then `wait_state(unit, "connected")`, before publishing: for a moment the status still shows the old session's `connected`. `online` comes after the SUBSCRIBEs and the first values of the session, at most 10 s after them. Protocol 3.1.1 is a setting (`protocol="3.1.1"`), the broker accepts both; the broker's log line `(p5, ...)` or `(p4, ...)` says which one a connection used, and `Client X [addr] disconnected.` against `Client X [addr] disconnected: connection closed by client.` tells a DISCONNECT from a socket that just closed (Mosquitto 2.1.4 prints no `closed its connection` or `Socket error`). Durations are device time: `_Pace` compares the guest's `uptime_ms` with the host's clock over a window and fails outside 0.8 to 1.25 guest seconds per host second. A test that stops half way leaves its containers for the exit trap of `ci-run.sh`; by hand: `docker rm -f $(docker ps -aq -f label=nova-l2=mqtt)`. `ci-run.sh nova smoke` sets the switch; its exit trap removes the broker containers of its own run (label `nova-l2-run=$NOVA_L2_RUN_ID`) that a killed test left.

`test_mqtt.py` (one chain for the module: `test_reset.chain_unit` with an `nvs` that holds an enabled MQTT record for the first broker, a vehicle charging): 6.2 `test_scenario_provisioned_unit_connects_and_is_available`, `test_scenario_state_topics_at_the_bounded_rate` (130 s of a charge, gaps between publications, the 60 s refresh), `test_scenario_nova_loses_power` (the chip held in reset with `en low`, the will within 60 s); 6.3 `test_scenario_broker_restarted` (30 s down), `test_scenario_broker_changed`, `test_scenario_wrong_password` (MQTT 5 and 3.1.1, the 60 s between attempts counted in the broker's log), `test_scenario_station_link_cut`, `test_scenario_topic_moved`, `test_scenario_broker_set_to_mqtt_3_1_1`; 6.4 `test_scenario_readings`, `test_scenario_oversized_packet_under_mqtt_3_1_1` and `test_scenario_oversized_packet_is_counted_under_mqtt_3_1_1` (the session ends and Nova reconnects; the oversized-or-malformed count rises by one), `test_scenario_oversized_message_under_mqtt_5`, `test_scenario_restart_empties_the_readings`, all read back through `GET installer/measurements`, and `test_scenario_six_values_arrive_under_their_names` (`m2-measurements-page` INV2); 6.6 `test_scenario_readings_write_nothing_to_flash` (120 s, 2 broker restarts, in the suite; no `config: store` line but the charging unit's own energy-meter save every 300 s, and the `nvs` erase count unchanged) and `test_scenario_ten_minutes_of_readings` (10 minutes, 5 restarts: a manual soak, it needs `NOVA_L2_SOAK=1` like `test_isolation.py` and is never set by `ci-run.sh` or a workflow; `NOVA_L2_MQTT_SOAK_S` with `NOVA_L2_TRIAL=1` shortens it). Limits to know: esp-emu has no control to drop its access point, so the station link cut is a join of esp-emu's own network through the station (the link goes down after the 1 s grace and up again; while it is down the console's `mqtt:` lines are the only view, the HTTP route is out too); the will after a chip reset is read with the chip held in reset, because a reset that boots at once reconnects with the same client id and the broker publishes the will on that takeover; `test_console_secrets.py::test_scenario_mqtt_password_stays_private` (task 6.7) searches every answer, event, console line and the ring for the broker's password. A broker in Docker on one host is not Home Assistant's Mosquitto, a router or a radio: L3 (group 9).

`test_mqtt_state.py` (change `m3-mqtt-discovery`, task 2.3; its own chain, the unit behind a TCP forwarder of the module so that a session can be cut while the observer stays; `artifacts/mqtt-state/`, about 4 minutes): the values of a session and `online` after them, a pause, a cut RAPI link (`None`), "State changed during a cut", `online` at 10 s behind a slow broker and `offline` for a session closed before it, and a grid power value every 100 ms, each carrying its send time, none older than 2 s when decoded while all 47 values go out. It uses the test image's `POST /debug/mqtt {"ack_delay_ms","trace"}`: a wait after each publish, which stands for a broker that acknowledges late (esp-emu's network acknowledges itself, so nothing on the host can), and a console line for each publish's time and each message decoded.

`test_mqtt_commands.py` (change `m3-mqtt-discovery`, task 3.2; its own chain, behind the same forwarder; `artifacts/mqtt-commands/`, about 5 minutes): the commands of `<base>/set/` (a limit with its topic updated within 2 s, mode Off, a Boost in mode Scheduled, a resume refused as too soon, a retained resume dropped), four commands over HTTP and a pause over MQTT while the control loop is held, and the option stored off 20 times under commands sent every 20 ms: each value is used once, so the limit in force tells when its command was sent. Mosquitto never refuses a SUBSCRIBE, so `mqtt_support.StubBroker`, a broker in Python for one client, refuses (0x87, or 0x80 under 3.1.1), leaves without an answer or answers late the subscriptions it is told to, sends messages before the answer to a subscription, and several in one packet. The flood of commands is in `test_mqtt_flood.py` (manual).

`test_mqtt_discovery.py` (change `m3-mqtt-discovery`, task 4.3; its own chain, behind the same forwarder; `artifacts/mqtt-discovery/`, `figures.txt` for the times of a pass; about 5 minutes): the announcements of Home Assistant, seen by an observer of every topic, with no Home Assistant: option never on, turned on (50 entities with their values within 30 s of the PUT), schedule turned on, a badge required then free again, installer maximum raised and lowered, a start of Home Assistant, a reconnection with load shedding on (age of the meter values and RAPI gap during a pass), a pass on `StubBroker`, which sends nothing, the chip held in reset, commands then the option turned off.

`test_mqtt_certificate.py` (change `m6-mqtt-tls`, tasks 1.4 and 3.1; its own chain, random bytes in the whole data partition; `artifacts/mqtt-certificate/`, about 3 minutes; the update needs `NOVA_L2_OTA_B`): the certificate of the broker stored, replaced during an Off, kept after a restart and an update, a restart asked during a store (`/debug/history-hold`), removed, erased by a factory reset asked during a store; the refused bodies and a client that leaves; no session, even with the MQTT page open; no attempt once a restart is requested; `tls` on, which opens no connection until task 3.2. Oracles: the API, the flash read back, the log of the broker.

`test_vehicle.py` (change `m3-vehicle-data`, task 4.2; its own chain, behind the same forwarder, with load shedding on; `artifacts/vehicle/`): the values of the car. Topics stored during a charge with the meter's value kept, live values in the state and on the topics, a change of unit, a change of topic that forgets the last live value, a limit of 80 % reached by a message then asked again and kept by a restart, a retained value that does not stop, a command refused without a value, and on `StubBroker` a vehicle topic refused or never answered.

Load shedding (change `m2-load-shedding`, group 5; same switches as the MQTT tests; `artifacts/shedding/`, `figures.txt` for the measured delays). `test_shedding.py` uses one unit for the module, in file order (`test_reset.chain_unit`, single-phase at 32 A, the vehicle in the simulator's direct mode, 9000 W limit): `shedding_support.py` publishes chosen values and runs a house plant (grid power = house + 230 V x the vehicle's current). Scenarios: 5.1 the helpers read back; 4.4 the settings applied without a restart; 5.2 the `$SC` delay of a house load step; 5.3 the stale meter with fallback `min` and `stop`; 5.4 the recovery after a stop (burst, two readings 5 s apart, dwell, rise filter); 5.6 a topic changed during a charge; a house step on three phases; `m2-measurements-page` 4.2, a save on either page (`test_scenario_save_during_a_charge`, fallback `stop` and `min`: readings empty at the 200, the fallback until two new readings; `test_scenario_received_limit_and_a_save`, live and retained; `test_scenario_each_page_leaves_the_other_after_a_restart`; about 7 minutes); 5.5 a controller reboot, a broker restart, a Nova restart and a Nova update; 5.7 retained values; 5.9 `no_source` and `input_missing`; m2-pause-across-restart 5.1 and 5.2 (before the Nova update, on the entry 1 of the flashed unit): a reset during a stop takes the pause over (installer restart, panic on core 0 and on the control loop, hung control loop) or finds no note (a pause command, Off sent to a hung loop); `m4-unlock-every-pause`: a controller reboot during a stop, its boot lock released with the gate still closed; 5.7a and 5.8 one 10-minute charge at the limit from the plug-in (no `$FS`, cap never under 6000 mA, no `nvs` erase, main stack). Durations read on the host are scaled by the guest's pace and the test fails outside 0.8 to 1.25. The flood half of 5.8 is `test_mqtt_flood.py` (six topics, shedding enabled; manual soak). Last in the file, the overrun signal (`m5-overrun-signal` 6.1 to 6.3 and 6.5, 10 s delay, judged at the relay): the two steps with a lost meter and a meter that stops, the wait and the restart at 6 A, a reading before the delay, a signal that stays on, `unavailable`, a restart of Nova, a broker restart with a retained signal, a broker that refuses the signal topic alone.

Solar charging (change `m2-solar-divert`, task 7.3; same switches as the MQTT tests; `artifacts/solar/`, `figures.txt` for the measured delays). `test_solar.py` uses one unit for the module, in file order (`test_reset.chain_unit`, single-phase at 16 A, the vehicle in the simulator's direct mode, hold 30 s, refresh delay 10 s), with the publisher and house plant of `shedding_support`: option refusals and mode Solar during a charge without sun; Resume and Off to Solar without sun; start, rise, cloud and return of the sun; `unavailable` then a dead feed; a restart during a solar pause and during a charge; battery first with a plant that yields; solar power for the car; mode Solar chosen without a vehicle, which pauses at once, then 10 minutes without a vehicle with `flash.ops` and the `nvs` bytes unchanged. Each is asserted from the state and the relay's frame log. A start takes 60 s of sun and the 30 s dwell in real time, so the file takes about 27 minutes. "Sun back during the hold" needs a hold over 60 s: L1 only.

Files of the suite that the paragraphs above do not describe (each has a docstring with its spec scenarios, oracles and limits; all esp32s3 only, `NOVA_L2_HTTP=1`, logs in `artifacts/<name>/`):

| File | What it checks |
|---|---|
| `test_api_routes.py` | http-route-table 1.1 and m3-settings-by-subject 3.3, a unit without a controller, then an unclaimed one on its access point, about 1 min 20 s: each route behind a session without one (401, also with a malformed body), then every read and every write with one, told apart by their answers so that two handlers exchanged in the firmware are seen; the tables must name the routes of `crates/api/tests/http_routes.rs`, which has the order of the refusals. Then the open pages: every route with no page, the ten and each alone (the pages of each route read from `crates/api/src/route/access_tests.rs`), no CORS header, the factory reset, the MQTT password and the broker's address, the three system routes, `info` on the stream and after a restart, and the access point with an unreadable system record. Prints the main stack and the heap |
| `test_commands.py` | the user command path: prompt reply, a stalled control loop (504, nothing applied after the stall), cancelled requests, the 1000-command wake latency, commands on corrupted storage |
| `test_input_token.py` | change `m3-http-inputs`, task 4.1, the token of the reports, a unit alone: issued, replaced, revoked, each across a power cut (`en low`), a client lost before and during an issue, then a new claim on the flash that a factory reset left, over the access point; no token on the console |
| `test_http_inputs.py` | change `m3-http-inputs`, tasks 4.2 and 4.3, one chain unit, in file order, helpers in `http_input_support.py`: MQTT disabled from the boot and the house meter over HTTP (the house step and both fallbacks are the scenarios of `test_shedding.py` themselves), a null, refused reports, a store or a change of the token while a body arrives, reports until a requested restart; then a broker: phases of both kinds, the broker lost, a phase removed then back, solar with battery first and MQTT turned off. Needs `NOVA_L2_MQTT=1`; `figures.txt` ; the overrun signal over HTTP, alone and beside a meter over MQTT, and its null (`m5-overrun-signal` 6.3, 6.4) |
| `test_vehicle_http.py` | change `m3-http-inputs`, task 4.4: the values of the car over HTTP, MQTT disabled until the last test: a store of the vehicle settings during load shedding, nulls, the remaining time after a resume, a limit after a new plug-in, then Home Assistant's entities when the source changes. Needs `NOVA_L2_MQTT=1` |
| `test_http_inputs_load.py` | change `m3-http-inputs`, tasks 4.5 and 6.2: a report each second for 60 s on an idle unit without a flash operation, a client that keeps its connections; two fast senders and a pause; an Off under four streams, idle clients, reports, MQTT and commands; reports of both groups across an upload of image B beside two streams (task 6.2): the meter silenced then back, the restart, the sources and the token kept, no change before the mark. `NOVA_L2_SOAK=1` (manual) makes it 600 s. Needs `NOVA_L2_MQTT=1`; `figures.txt` |
| `test_installer.py` | the installer limits and system resources through a login: commissioning, a decrease applied within a control cycle, `GET` agreeing with the applied current, the busy case |
| `test_reset.py` | factory reset and restart, one unit per test: reset during a charge (`$FS`, erase, no `$FE`), a client that goes away during the 202, a restart accepted mid-reset |
| `test_scenarios.py` | scenarios 2 to 7 of addendum section 4 (plug, charge, unplug; limit down then up; controller reboot; Nova reboot with the records surviving; link cut 10 s and 90 s; garbage frames) and the two-installer-PUTs-with-a-stalled-core check (`m1-api-v1` 8.5) |
| `test_controller_health.py` | change `m3-controller-health`, task 2.3: a charging unit whose controller goes hot (the relay's `hot quarter`) then cools: `limits.temperature_ma`, the warning `temperature_limited`, `permitted_ma` unchanged, and the fault counts of `info` (`artifacts/controller_health/`) |
| `test_led.py` | change `m4-status-led`, task 1.6, the status LEDs from the log lines of the `test` image (an emulator image has no driver), one chain unit, the tests in the order written, about 2 min: the start test; green, yellow and teal, teal within 1000 ms of the frame that says the controller charges; white while the link is cut; rest after 10 s and a press that wakes; a fault steady red at the normal brightness, and at 10 % with the brightness 0 %; settings applied at once and kept through a restart. Figures in `artifacts/led/figures.txt` |
| `test_display.py` | change `m4-controller-display`, task 1.6, Nova's text on the controller's display, with the relay answering `$F0`, `$FP` and `$FB` by itself (what Nova sends, nothing of what a controller draws): the address with only the access point up (a boot of its own), then one chain unit with `sntp_server.py`, in the order written: the default, a charge, pauses by the schedule and by the user, a fault and its end, a restart of the controller, French and the controller's text across restarts of Nova, a relay that refuses `$FP` |
| `test_controller_settings.py` | changes `m3-cable-current-detection` 3.3 and `m3-controller-installer-tools` 3.4, the controller's own settings on a 9.x controller: before the first sync and with the controller silent; refused with a vehicle; service level (Normal refused, Off done), controller maximum (24 then 32 A, then Nova's current), hardware maximum once, safety checks and their confirmations, cable detection (20 A cable, no rating, lost reply, lost write, controller without the command), calibration, display, fault counts, core 1 stalled, low heap; every write checked frame by frame in the relay's log (`artifacts/controller_settings/`) |
| `test_controller_restart.py` | the restart of the controller: refused during a charge, a 14 s start (200) with everything else 503 meanwhile, `too_soon`, the pages open without the password, a start never seen (504), a client that leaves, Nova's unattended restart held (on the access point) (`artifacts/controller_restart*/`) |
| `test_controller_faults.py` | the checks that fail at a start: which setting is turned off in which state, a pause asked during a start that fails, the restart from a fault and with a stuck relay, the boot lock, a setting saved in Off after the controller, then Nova restarted, a controller restarting in a loop (`artifacts/controller_faults/`) |
| `test_captive.py` | m1-setup-network 4.1: the access point's captive redirects (probe paths, typed address, foreign Host on the UI) and the 403 on the station and for API paths; a DNS query through the UDP forward gets no answer on the station. Not covered: DNS over the access point (esp-emu's UDP forward reaches the station stack only) and the station forward of a unit whose access point is up (esp-emu sends new TCP connections through the access point then): both L3 |
| `test_wifi_join_ap.py` | m1-setup-network 4.3: `POST installer/wifi-join` over the access point against esp-emu's `myssid`: refusals, wrong password (`wrong_password` after about 21 s), absent network, a join during a scan, the right password (record, `info`, access point kept), `join.stage_worst_us`, a password scan of answers, ring and console |
| `test_board_button.py` | m4-physical-recovery 1.3, 2.2, 3.2 and 3.3 (`NOVA_L2_NETWORK=1`, one unit per test, no relay except for the reset): the stages of the simulated button (`/debug/button`) and their prompts, a tap; the temporary access with the station connected (password in force, station back, a second request, the end shortened by `/debug/ap-window`, no restart); the default password refused; a request during a scan; during an upload, and an end that falls during one. The reset from the button on the chain of `test_reset.chain_unit` (also `NOVA_L2_HTTP=1` and `NOVA_L2_CONTROL=1`): a used unit reset and set up again (former PIN, session and input token refused, badges, history and meter empty, no `$FE` before the commissioning); the gesture refused during a charge, with a sleeping vehicle, with the link down and during an upload, with nothing after it. Figures (time to open, lowest free heap) in `artifacts/board-button/figures.json` |
| `test_wifi_join_station.py` | m1-setup-network 4.4 and 4.2: a setup that nobody finishes (override `/debug/join-restart-delay` 10 s, one restart, station only after it), then joins through the station (the 1 s grace, the link down and up, no restart, a wrong password with the `nvs` partition unchanged) |
| `test_setup_restart.py` | m1-setup-network 4.4: a restart requested earlier than the timed one; mode Off sent 1 s before the timed restart on a charging chain unit (`chain_unit(access_point=True)`), stored before the restart, no `$FE` after it. Helpers in `join_support.py` |
| `test_energy_meter.py` | m2-phases-energy-meter group 6: a three-phase unit's `power_w` and energy rate (6.1), an installer restart's meter flush and the session across it and across a chip reset (6.2, oracle: the console line `restart: energy flush <Asked\|Skipped\|Undecided> (waited for it <bool>)`), a controller reboot (`$FR` through the console, the relay's `--augment` boot `$AT` and `$AB`) with the vehicle plugged (6.3, probe A12 on the simulator), import and reset through the API with `busy` and `link_not_ready` (6.4), an Off behind a collecting energy store on a six-key map (`nova-nvs --aged-for-energy`, 6.5). Simulator divergence to know: it keeps the relay-closed flag 0x0040 in the sleeping state, so a console `$FR` with a vehicle plugged needs the vehicle to stop asking for charge, not a pause |
| `test_session_history.py` | change `m4-session-history`, task 3.1, the session history on the full chain, three-phase at 80 A (a session of 100 Wh takes 7 s), about 6 min: on a unit with an aged map, an Off sent during the meter store that makes a row due is stored before the row; then one unit, in file order, with `sntp_server.py` and random bytes in the data partition: the first session and a restart between the erase of the sector and its row (`/debug/history-hold`), a session under 100 Wh and a restart 10 s after an unplug, a restart in the middle of a charge, a chip reset just after an unplug (`/debug/config-delay`), a restart while a row is written, an update to image B (`NOVA_L2_OTA_B`), a factory reset and a new commissioning (`write-region` of a new `nvs` image). Oracles: `GET /api/v1/history`, the console lines `history: ...` and `restart: ...`, the flash read back (`artifacts/session-history/`) |
| `test_rfid.py` | change `m4-rfid`, tasks 3.2 and 4.1, a fresh unit per test (`nova-nvs --rfid`, helpers in `rfid_support.py`), with the simulated reader of the test images (`POST /debug/rfid`): start, stop and restart by badge alone, a held one counted once; a stalled reader and a stuck line reported failed within 11 s (a remote Resume of a vehicle that is seen is then refused), core 0 never 100 ms late; a badge lying on a returning reader; a tap during a factory reset; no badge number in the console. The PN532 and its bus are L3 (`artifacts/rfid/`) |
| `test_rfid_admin.py` | change `m4-rfid`, task 4.2: adding a badge from two pages (WebSocket events without a number or name, a known badge refused, the added one charging), the three ways an addition ends by itself, the guarded routes and the list keeping one badge while access is required, an unknown badge on the state, the screen and the LED (forgotten at once by a known one; no wake with access free) |
| `test_rfid_remote.py` | change `m4-rfid`, task 4.1: both remote policies over HTTP and MQTT with a retained `ON`, `charge_enabled` following the permission, a stop by badge after a remote start, no identity on any topic. Needs `NOVA_L2_MQTT=1` |
| `test_rfid_faults.py` | change `m4-rfid`, tasks 2.6 and 4.1: unplug, reader lost during a charge, controller restart, installer restart, a stop tap while the RAPI link is cut, an edit of the list racing a tap; `m4-reader-bus-guard` 2.1: an Off and a restart with a reader stuck in a transfer |
| `test_rfid_load.py` | change `m4-rfid`, tasks 4.1 and 4.2: the reader stalled during HTTP load and an authorized charge, in both core layouts, after the same load with a working reader (20 requests a second; core 0 never more than 50 ms late; the single-core case needs `NOVA_L2_SINGLE_IMAGE`) |
| `test_rfid_ota.py` | change `m4-rfid`, task 4.1: an over-the-air update while a badge's permission is active (the charge paused first: an update is refused during a charge) ends the permission. Needs `curl` |
| `test_session_limit.py` | m2-session-limits 5.1 and 5.2 on one three-phase unit at 32 A, about 15 min (the limits count in real time): 300 s set through the API reached, then the unplug and the next car; 7200 s across an installer restart and a power cut of both (`en low` while the relay runs `reboot lock no-ab`, the simulator left awake and not charging); 1000 Wh restarted the moment it is reached (stored first, `/debug/config-delay`), then the power cut: still reached, the boot lock released asleep (`$FS` then `$SB`, no `$FE`), the car leaves, the next one charges. Simulator divergence to know: it reads no pilot while asleep, so its EV-connected flag does not follow an unplug (a real controller's does); the test wakes it to read it and Nova pauses it again. Figures in `artifacts/session-limit/figures.txt` |
| `test_schedule.py` | m2-schedule-boost 6.1 to 6.3, mode Scheduled and Boost, one fresh unit per test with `sntp_server.py` as its time server (build the image with `NOVA_SNTP_PORT`, as `ci-run.sh nova build` does), about 45 min (the slots count in real time): two slots of two minutes; a silent time server, then none; a restart and a power cut in a slot, outside and during a Boost; the flash writes over a slot and a Boost against the same charge in mode Normal; the worst command with six daily slots and summer time. Figures in `artifacts/schedule/figures.txt`; m3-schedule-random-start 1.8, a start delayed by 3 min or more with a restart of Nova during the delay (MQTT included, needs `NOVA_L2_MQTT=1`) |
| `test_manual_start.py` | change `m5-manual-start`, tasks 6.1 and 6.2: a car that waits, started over HTTP and by `$AN 0`; power cuts of both, restarts of Nova alone (`en low`/`en high`, and a new emulator process on the flash read back, both reset cause 1), a started charge held by load shedding (meter over HTTP). The frames are read at the relay. The simulator is woken once at a plug-in or unplug during a pause, as for `test_session_limit.py` |
| `test_pause_flood.py` | pause and resume at 10 Hz for 300 s during a charge, `$FE` counted at the relay (`m1-api-v1` 8.4); manual soak, `NOVA_L2_SOAK=1` |
| `api_guard.sh` | not pytest: curl against the `test` image for `m1-api-v1` 8.3 (foreign Origin, rebinding and trailing-dot Host, an extra host name stored then accepted after a restart, look-alike media types, oversized body, foreign-Origin WebSocket upgrade, 4th WebSocket client, 6 wrong PINs with `Retry-After`). `tests/l2/api_guard.sh [merged-image]`, exit 0 when every case answers as designed; not run by `ci-run.sh` |

For `nova` the script also starts the relay with `--augment` and sets `NOVA_L2_CONTROL=1`: the `Charger` drives
the link on core 1 (change `m1-firmware-integration`, task 3.1), so "decoded" means the charger's `Link(Up)` and a
`Status(...)` other than the boot-time `Unknown`, and three checks read Nova's commands from the relay's frame
log (`forwarded` and `answered` ESP→EVSE lines): `test_scenario_cold_boot_resync_order` (`$GV $GY ($SY) $SV $GE
$GC $GS`, then the target first), `test_scenario_controller_reboot_target_resent_before_gv` (relay `reboot`: the
target in force, plus the comms-loss `$SC 6 V` after a pause, then `$GV`; a poll already on the wire is allowed
only if Nova's console logged it before the `$AB`, no host-time bound; no `$SY <i> <a>` again) and
`test_scenario_boot_lock_released_only_after_a_current_generation_target` (no `$SB` at all without a `$FE` in
the log; every `$SB` after the resync's `$GS`, with no `$FS` as the last run state since it and the run current
`$SC n V` as the last target frame before it, so the comms-loss `$SC 6 V` after a pause does not count; no RX
loss, i.e. no `dropping to the next line end`, and no `not consumed by the tick` in the whole run). The boot-lock
check needs one synced generation with a target, so it also runs alone. Until the `nvs` records load (task 2.4)
the image boots as a fresh unit with no installer maximum, so its target is a pause and it never sends `$SB`:
the `$SB` rule is checked, but only in that negative form.
The single-core layout of ESP32 chips older than v3.0 (`firmware/esp32/src/cores.rs`; esp-emu reports v3.0
on esp32 and v0.0 on esp32s3, both dual-core) runs the same smoke with
`L2_BUILD_ARGS='--features force-single-core'` on either chip: on esp32s3 the control thread has the top
priority and the station join is checked too; on the esp32 `emu` image (`emu-poll-rx` never blocks) it
shares the main thread's priority.
`esp-emu --control-tcp <host:port>` answers `read-region <offset> <length> <file>`: it dumps flash bytes, checked
against a `build.sh --nvs` image (design `m1-firmware-integration`, Open Questions).

## Debug console (change m1-debug-console, design D2 to D7; L2 only)

Nova keeps the last 4 KiB of its own log (every `rapi: <ms> TX|RX ...` frame line and its `console:` lines included) in a ring
and sends it on `/api/v1/events` to any client that asks, with no token. Commands go through two installer routes. Nothing
here is hardware evidence; the contract is `api/openapi.yaml` (`/api/v1/events`, `/api/v1/installer/console`,
`/api/v1/installer/console/rapi`).

**A unit.** On a real unit use its address instead of `10.0.2.2` below and drop `--connect-to`/`host=`/`port=`. For L2,
`hold_unit.py` boots the chain of `test_reset.chain_unit` (commissioned at 16 A, claimed with `nvs_support.TEST_PIN`,
a vehicle charging) and holds it; esp-emu forwards the unit's port 80 to `127.0.0.1:<port>`, and the unit answers only
`Host: 10.0.2.2`:

```sh
cd tests/l2 && export PATH=$HOME/.local/bin:$PATH
.venv/bin/python hold_unit.py &            # build the image first: firmware/esp32/build.sh test esp32s3; wait for "READY <port>"
PORT=<port from READY>                     # about 2 minutes: the charge starts after the 30 s minimum off time
c() { curl -sS --connect-to 10.0.2.2:80:127.0.0.1:$PORT "$@"; }; U=http://10.0.2.2
```

**Read the log without a token.** Open `/api/v1/events`, send one text frame of at most 125 bytes, read `console` messages
(`text` is whole lines; `next` and `boot` are the cursor). `{"console":{}}` starts at the oldest line held,
`{"console":{"after":<next>,"boot":"<8 hex>"}}` resumes (a `boot` that is not the unit's current one, or an `after` the ring
has not reached, reads as `restarted: true` from the oldest line; lines overwritten meanwhile show in `dropped`), and
`{"console":null}` stops. The session advances its own cursor, so send the cursor only after a reconnect. At most one message
per 500 ms per client; states and `info` messages come on the same stream and are skipped here. Python `websockets` (a
scratch venv: `python3 -m venv /tmp/wsv && /tmp/wsv/bin/pip install websockets`; it is not a dependency of the suite):

```sh
cat > /tmp/console_read.py <<'EOF'
import asyncio, json, sys, websockets
port, cursor = int(sys.argv[1]), sys.argv[2:]          # [<next> <boot>] to resume
sub = {"console": {"after": int(cursor[0]), "boot": cursor[1]} if cursor else {}}
async def main():
    async with websockets.connect("ws://10.0.2.2/api/v1/events", host="127.0.0.1", port=port) as ws:
        await ws.send(json.dumps(sub))
        async for raw in ws:
            m = json.loads(raw)
            if m["type"] == "console":
                print(m["text"], end="", flush=True)
                print(f"# next={m['next']} boot={m['boot']} dropped={m['dropped']} restarted={m['restarted']} "
                      f"rapi_console={m['rapi_console']}", file=sys.stderr, flush=True)
asyncio.run(main())
EOF
timeout 15 /tmp/wsv/bin/python /tmp/console_read.py $PORT 2> /tmp/cursor.txt | grep -c 'rapi: .* TX'   # frame lines of the first message(s)
tail -1 /tmp/cursor.txt                                    # "# next=N boot=xxxxxxxx ..."
timeout 10 /tmp/wsv/bin/python /tmp/console_read.py $PORT N xxxxxxxx   # only lines after that cursor
```

`websocat` 1.14.1 (run against `hold_unit.py` on 2026-12-16, tree fa4c750; needs `jq` for the second step). It sends a
message per input line, so keep stdin open while you read: `(echo '{"console":{}}'; sleep 30) | websocat -t ws://<unit>/api/v1/events`,
then `... | jq -r 'select(.type=="console") | .text'`. Through esp-emu's `hostfwd` the unit needs `Host: 10.0.2.2`, and
`-H='Host: 10.0.2.2'` does **not** work (websocat keeps its own `Host: 127.0.0.1:<port>` and adds yours: two `Host`
headers, 403). Set the URI the handshake uses and connect to the forwarded port by hand instead:

```sh
(echo '{"console":{}}'; sleep 30) | websocat -t --ws-c-uri=ws://10.0.2.2/api/v1/events - ws-c:tcp:127.0.0.1:$PORT \
  | jq -r 'select(.type=="console") | .text'          # the lines; `jq -c 'select(.type=="console") | del(.text)'` shows the cursor
```

Reading is user level and open on the LAN: the ring holds no PIN, token, body or passphrase
(design D7).

**Send commands (installer session, option on).** The option `rapi_console` is runtime only: it is off after every restart and
cleared when the last installer session ends.

```sh
TOKEN=$(c -H 'Content-Type: application/json' -d '{"pin":"482913"}' $U/api/v1/auth/login | jq -r .token)   # nvs_support.TEST_PIN
H=(-H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json')
rapi() { c "${H[@]}" -w ' [%{http_code}]\n' -d "$(jq -nc --arg command "$1" '{$command}')" $U/api/v1/installer/console/rapi; }
rapi '$GE'                                                  # 409 console_disabled: the option is off
c "${H[@]}" -X PUT -d '{"rapi_console":true}' $U/api/v1/installer/console    # {"rapi_console":true}
rapi '$GE'                                                  # {"id":2,"command":"$GE","outcome":"ok","reply":"16 8001","effect":"none"} [200]
c -H 'Content-Type: application/json' -d '{"limit_ma":10000}' $U/api/v1/commands/permanent-limit   # user limit 10 A (below the 16 A installer maximum)
rapi '$SC 16 V'                                             # outcome ok, effect "restored": above the 10 A target, Nova lowers it back
rapi '$SC 8 V'                                              # effect "kept": below the target, Nova never chases it
```

The answer is `{id, command, outcome, reply, effect}`: `outcome` `ok | nk | unconfirmed | link_lost | expired`, `reply` escaped
as console lines, `effect` what Nova does next (`none`, `kept`, `restored`, `not_undone`). While the stream is open the
request shows as lines with the same `#<id>`: `console: #<id> installer $SC 16 V queued`, `console: #<id> note: <effect>`,
`console: #<id> sent seq <SS>` right before `rapi: <ms> TX $SC 16 V :<SS>^..`, `console: #<id> ok`, and, when Nova undoes a
set within 10 s, `console: #<id> re-applied by Nova` right before its own `rapi: <ms> TX $SC 10 V ...` frame. To see them, read
the stream (above) while sending, or `grep 'console:'` on the reader's output.

**Refusals** (nothing is written to the controller; the body is `{"error":{"code":"command_refused","reason":"..."}}` unless noted):

| Status | `code` / `reason` | Example |
|---|---|---|
| 401 | `unauthorized` (body `{"error":{"code":"unauthorized"}}`) | no or expired session |
| 409 | `console_disabled` | the option is off |
| 422 | `forbidden` (a `hint` for `$SC 16`) | `$FF G 0`, `$SC 16` (no `V`: `"volatile only: `$SC 16 V`"`), `$FC` |
| 422 | `managed` | `$SY 30 6`, `$SV`, `$SB`, `$F1`: the link owns them |
| 422 | `unmanaged` | `$S0 1`, `$SH`, `$ST`: persist something Nova does not manage |
| 422 | `unsupported` | `$F0 1`, `$T0`, unknown codes |
| 422 | `invalid` | empty, longer than 32 B, doubled space, `: ^ *`, wrong argument count or range |
| 422 | `above_installer_max` | `$SC 17 V` with a 16 A installer maximum (or the cable cap) |
| 409 | `fault`, `charging`, `stale`, `capacity_mismatch`, `too_soon` (with `retry_after_s`) | `$FD` or `$FR` while charging; `$FS` twice (the second is `too_soon`, `retry_after_s` 60, counted from the first send; the first one pauses the charge of the held unit); `$FE` before the charger's minimum off time is over |
| 409 | `link_not_ready` | the RAPI link is not synced |
| 503 | `busy` | a console command is pending, or a factory reset holds the path |
| 504 | `outcome_unknown` | queued, no outcome within the bound; the command is never sent after this answer |

Run by hand on the held unit (2026-12-16, tree 83d85c1): every row up to `charging` and `too_soon`. `fault`, `stale`,
`capacity_mismatch`, `link_not_ready`, `busy` and 504 need injected faults (group 5 of `m1-debug-console`, `test_console.py`
and its successors) and were not reproduced by hand. A second login (the `c` login above) is a second installer session: at
most 2 exist at a time.

**The scenarios of group 5** (L2, manual local runs, `NOVA_L2_HTTP=1 NOVA_L2_CONTROL=1 NOVA_L2_AUGMENT=1`, esp32s3 `test` image;
`export` the paths of `ci-run.sh nova`, `NOVA_L2_SINGLE_IMAGE` for the single-core layout): `test_console.py` (reading and the first
commands on a claimed unit), `test_console_chain.py` (one charging unit for the module: the reading scenarios of 5.1 and the
commands of 5.2; about 25 min, tests depend on the order of the file because the minimum off time cannot be shortened),
`test_console_load.py` (`$FR` and the 60 s console flood, once per core layout: dual then single) and `test_console_secrets.py`
(5.4, an unclaimed unit). `console_support.py` holds their helpers (a stream reader that keeps every line, the relay-clock mapping,
the relay-log parser). The simulator answers `$FR` with `$OK` and never sends `$AB`; the relay's `--augment` therefore reboots
the simulated controller after `--fr-boot-delay` seconds (5 by default; `tools/nova-rapi-relay/README.md`), so the time to `$AB`
those tests record is the relay's, not a controller's (L3, task 6.3).

## Web UI smoke (change m1-web-ui, task 9.1; L2 only)

`test_ui_smoke.py` drives the UI the unit itself serves in headless Chromium (Playwright for Python) on the chain of
`test_reset.chain_unit` (claimed and commissioned, so the first-run setup does not take over). One test, seven steps: load and
live state; a pause then a resume (the click reaches the relay as `$FS`, the state confirms; an early Resume is refused with
"Try again in" and the button stays off until it can be pressed); a Nova restart (esp-emu `reset`: "No connection to the charger"
with the last values greyed and "As of", then the page reconnects by itself, no reload); a RAPI link cut of 25 s (relay `cut`:
"Charging controller not responding", no current figure on the page); the two faults compared (D3); Settings > Developer >
"Open console" (console lines over the stream, and no `/api/v1/console` request: every request, WebSocket and frame of the page is
recorded). Texts and ARIA roles of the English locale, no CSS selectors. Screenshots of each step (and of a failure, with the
page text and the stream timeline) go to `artifacts/ui-smoke/screens/`.

**Extra dependency.** `pip install playwright==1.66.0` (the version of `web-ui`'s `@playwright/test`, so the same Chromium build)
and `playwright install chromium` (about 150 MB in `~/.cache/ms-playwright`; on a bare Linux machine `--with-deps` also installs the
system libraries, with apt). `ci-run.sh nova smoke` does both in `.venv` (the browser only for the whole suite on esp32s3, with
`--with-deps` when `CI` is set); `smoke-pr` does not run this test. Without the package or the browser the test fails under
`NOVA_L2_STRICT=1` and skips otherwise. It is switched on by `NOVA_L2_HTTP=1` like the other chain tests and skips on the classic chip.

**Reaching the unit.** The unit answers only `Host: 10.0.2.2`, and its stream accepts the page's own origin only (the `Origin` of an
upgrade must name the `Host`). Chromium runs with `--host-resolver-rules="MAP 10.0.2.2 127.0.0.1:<hostfwd port>"`: the page loads
`http://10.0.2.2/` and its origin, Host and Origin are those of a LAN client, so nothing in the firmware is relaxed.

```sh
cd tests/l2 && .venv/bin/pip install pytest playwright==1.66.0 && .venv/bin/playwright install chromium
export PATH=$HOME/.local/bin:$PATH NOVA_L2_IMAGE=$PWD/../../firmware/esp32/dist/nova-test-esp32s3.merged.bin NOVA_L2_CHIP=esp32s3 \
  NOVA_L2_STRICT=1 NOVA_L2_AUGMENT=1 NOVA_L2_CONTROL=1 NOVA_L2_HTTP=1 NOVA_SNTP_PORT=12123       # + NOVA_L2_SIM_IMAGE as ci-run.sh
.venv/bin/pytest -q -s test_ui_smoke.py                                                           # about 2 min
```

What it does not prove: a phone, the AP, a real controller or any timing on silicon (L3, `m1-web-ui` task 10).

## OTA tests (change m1-ota, tasks 3.1 to 3.6)

`test_ota.py` (route and Nova-to-Nova update, no controller), `test_ota_timing.py` (task 3.3), `test_ota_refusals.py` (3.4), `test_ota_open_page.py` (m3-settings-by-subject 3.3: the Firmware page open), `test_ota_hooks.py`
(3.5) and `test_ota_rollback.py` (3.6, scenario 13) are manual local runs, switched on by `NOVA_L2_HTTP=1`; `test_ota_timing.py`,
`test_ota_refusals.py`, `test_ota_open_page.py` and `test_ota_rollback.py` also need the chain (`NOVA_L2_CONTROL=1`, `NOVA_L2_AUGMENT=1`, docker and `nova-rapi-relay`) and skip
without it (`test_ota.py` and `test_ota_hooks.py` need neither); `ota_chain.py` holds their shared helpers. `ci-run.sh nova all` and `smoke` collect them too (every `test_*.py`, flags set), and **`ci-run.sh nova build` builds their images** on esp32s3 `test`
(on 2026-12-14 it did not: with `NOVA_L2_STRICT=1`, which `ci-run.sh` sets, the 43 tests of these files failed at setup). The images, each
a `firmware/esp32/build.sh test esp32s3` call: A (`--version-suffix a`, merged), B (`--version-suffix b`), `--fail-boot 10 --version-suffix f`,
`--fail-boot 0.5 --version-suffix g`, `--fail-boot 0.5 --fail-boot-early --version-suffix e`, M (`--version-suffix m -- --features no-handover-note`, the older image of `test_ota_handover.py`, see "The older image" below), plus `spikes/fw-nostd`
(`NOVA_WIFI_SSID=myssid NOVA_WIFI_PSK=mypassword NOVA_MQTT_HOST=10.0.2.1 ./build.sh esp32s3 tls`) as the foreign image. Paths come from
`NOVA_L2_OTA_A`, `_B`, `_FAIL_10`, `_FAIL_0_5`, `_FAIL_EARLY`, `NOVA_L2_OLDER_APP` and `NOVA_L2_FOREIGN` (`ci-run.sh` exports them; defaults under `dist/`).
Run one file at a time (they time the guest). Logs in
`artifacts/ota*/`.

Run (from `tests/l2`, with `.venv/bin/pytest` (`ci-run.sh nova smoke` creates the venv), `esp-emu` and `curl` on `PATH`; build the images first with `L2_CHIP=esp32s3 ci-run.sh nova build`, see
`firmware/esp32/README.md` "Over-the-air update"; `export NOVA_L2_CHIP=esp32s3 NOVA_L2_SIM_IMAGE=<the digest in ci-run.sh>`): `NOVA_L2_HTTP=1 .venv/bin/pytest test_ota.py`
(route, update; 11 tests, about 4 min) and the same for `test_ota_hooks.py` (12 tests, about 9 min); `test_ota_timing.py` (5 tests),
`test_ota_refusals.py` (11) and scenario 13, `test_ota_rollback.py` (4 tests, about 6 min), also need the chain:
`NOVA_L2_HTTP=1 NOVA_L2_CONTROL=1 NOVA_L2_AUGMENT=1 .venv/bin/pytest test_ota_rollback.py`. Without the images, the tests skip
(`NOVA_L2_STRICT=1` fails instead). Scenario 13 is emulation addendum §4 "OTA plus rollback": `test_ota.py` covers the
Nova-to-Nova update and the client going away, `test_ota_rollback.py` the crash, the power cut and the early-reset
shapes of the new image, `test_image_validity.py` the self-mark itself (below).

The documented `curl` (design D2, `AGENTS.md`) was run as written against an esp-emu esp32s3 `test` image A on 2026-12-14
(station address 10.0.2.2 through `hostfwd`; curl's `connect-to` option points that name at the forwarded port, because the
unit refuses any other `Host`): login, then the upload of image B gave `202 {"project":"nova-esp32","version":"...b","foreign":false}`
and `/api/v1/info` `build` ended in `.b` after the restart.

### Not while charging: the update hold and the hand-over (changes m2-ota-not-while-charging and m2-pause-across-restart)

Since the change an upload is refused 409 `charge_in_progress` while the controller charges, and a Nova upload holds the
charger paused (the gate `firmware_update`) until it ends. A note in RTC slow memory, kept up to date by the control loop
during any pause of Nova's (not only an update's), hands the pause over to the next boot. The chain tests that update a charging unit therefore park the vehicle first
(`ota_chain.park_vehicle`: the simulator's `stop_charge`, state B) and restart the charge with `start_charge`. The
simulator's limits (design A20, R5) are never asserted: a plug-in while the controller sleeps raises no vehicle flag, the
sleep survives `$FR`, no button or timer wakes it (those are L3, tasks 9.7 and 9.9). The controller's own state comes from
the simulator's REST status (`state` 254 = asleep).

**Oracles of the note** (`firmware/esp32/README.md` "Hand-over note"): `boot: hand-over words <N|none>` (before the banner,
no time stamp: search from the reset, not from the banner; `ota_chain.NOTE_WORDS`), `boot: hand-over note
<valid|none|stale>` (`NOTE_BOOT`) and each change while an image runs, `control: hand-over note set (entry N)|clear` and
`network: hand-over note clear` (`NOTE_CHANGE`, `last_note`). The relay's controller starts with its boot lock shown until
Nova's first `$SB`, and there is no note before it: every test that expects one waits for that (`wait_lock_released`; `test_ota_open_page.py` once, before its first hold, which would otherwise pause the charge before the `$SB`).

| File | Tests (task) |
|---|---|
| `test_ota_timing.py` | `test_scenario_upload_during_a_charge` (6.1: 409 `charge_in_progress`, no `$FS`, the charge goes on; replaces `..._nova_update_during_a_charge`), `test_scenario_off_during_a_held_update_with_a_starved_cache` and `test_scenario_off_after_the_switch_under_a_starved_cache` (6.8, `ota_store.py`: aged map, `/debug/cache-lines` 0, `/debug/config-delay`); the three older tests update a vehicle parked in B |
| `test_ota_hold.py` | 6.2 `test_scenario_vehicle_connected_but_not_charging`; 6.3 `test_scenario_vehicle_plugged_in_during_an_upload`, `test_scenario_console_resume_during_an_update_hold`, and the relay-log check of I10 (`test_scenario_relay_log_of_the_hold_tests_has_no_forbidden_frame`); 6.4 the release paths (client gone at 300000 B, corrupted byte, stall, `storage_error`, a user pause kept); 6.5 comms loss (`..._hold_not_proven_with_the_link_down`, `test_scenario_link_cut_while_held`, `..._at_release`, `..._hold_proven_in_state_a`, `..._with_the_controller_already_paused_by_nova`, `..._held_upload_keeps_its_reserve_at_its_first_sector`); 6.12 `test_scenario_crash_during_an_upload` (m2-pause-across-restart 5.4: the note is `valid`, one `$FE`) |
| `test_restart_without_button.py` | change `m3-restart-without-button`, task 1.5: a controller without a front button (the relay's `--no-button`), one unit in file order: the button refused once and no warning; an installer restart during a load shedding stop (paused by Nova, one `$FE`, nobody asks); the same during a user pause (still a user pause, no wake, then a Resume); an update during its own pause only. MQTT switches as `test_shedding.py`; `artifacts/restart-without-button/` |
| `test_ota_handover.py` | 6.6 the hand-over (`..._held_by_the_update_only`, `..._with_no_vehicle`, `..._user_paused_during_the_upload`, `..._link_down_at_the_restart`, `..._note_used_by_one_boot_only`, `..._hand_over_hint_expires`, `..._stale_note_after_a_downgrade`) and 6.8 `test_scenario_installer_restart_after_the_switch`; the oracles of the note above; the figures (last body byte to restart request, boot to first state observation) go to `artifacts/ota-handover/figures.txt` |
| `test_ota_rollback.py` | 6.9 `test_scenario_new_image_that_resets_before_its_first_target_during_a_charge` (upload accepted with the link cut while the simulator charges, link restored after the restart) and `test_scenario_update_accepted_with_the_link_down_during_a_charge`; m2-pause-across-restart 5.3 and 5.4: the previous image refuses the failed image's note (`test_scenario_crash_during_the_first_30_s`), and the note of an update during a stop is read by the first boot of the early image alone (`test_scenario_new_image_that_resets_before_the_self_mark`) |
| `test_ota_refusals.py` | 6.10 `test_scenario_foreign_confirmed_upload_carrying_a_nova_image`, `test_scenario_foreign_confirmed_switch_leaves_no_note`; the foreign-image-during-a-charge test now reads 409 `charge_in_progress` (the admission check is not specific to Nova images) |
| `test_ota_hooks.py` | 6.4 a restored switch and a read-back mismatch release the hold (state lists no gate `firmware_update`) |
| `test_stream_heap.py` | 6.7 `test_scenario_held_upload_beside_event_streams` (chain: 2 and 3 streams + a held upload, 3 streams + an upload with the link cut) and the R7 comparison with `main`, manual only (`test_scenario_r7_min_free_under_traffic_on_main`, `..._on_this_change`, `..._decision_rule`; `NOVA_L2_R7_MAIN=1`, `NOVA_L2_R7_RUNS`, 12 by default; skipped otherwise) |

**The older image** of the downgrade test (design I13) is this tree's own `test esp32s3` image built with the test-only
feature `no-handover-note` (`ci-run.sh nova build`: `./build.sh test esp32s3 --version-suffix m -- --features
no-handover-note`, set aside as `dist/nova-test-esp32s3-m.bin`, `NOVA_L2_OLDER_APP`): it neither reads nor clears the note at
boot (no `boot: hand-over note` line, no hint) and never writes it at its restart, which is what an image from before this
change does, and nothing else differs. The test asserts the absent boot line of `m` and the `stale` line of the image it
uploads after. Like images A, B, f, g and e it is a normal set-aside image, so a missing one is a setup error under
`NOVA_L2_STRICT`. It replaced a cold build of `main` at 0b89ac66 on every nightly (about 10 minutes and several GB): owner
decision 2026-12-20, nothing of another commit is built in CI. The feature implies `test-hooks`, so `build.rs` refuses it in
release and emu images (`firmware/esp32/check-guard.sh`).

**The R7 comparison with `main`** (design R7, task 6.7: "this change vs `main` at 0b89ac66", 12 runs each, 2 and 1 streams, then
the decision rule) is a one-off made at merge time, not a regression test, and manual like the soaks. It needs the image of
`main` at 0b89ac66, which only `ci-run.sh nova baseline` builds (pinned, `L2_BASE_COMMIT` overrides; fetched by sha when the
clone lacks it; a scratch worktree and `CARGO_TARGET_DIR`, both removed afterwards; about 10 minutes and 3 GB cold; set aside
as `dist/nova-test-esp32s3-base.bin` and `.merged.bin`, suffix `base`):

```sh
tests/l2/ci-run.sh nova baseline && L2_CHIP=esp32s3 tests/l2/ci-run.sh nova build   # the images (build: the one under test)
NOVA_L2_R7_MAIN=1 L2_CHIP=esp32s3 tests/l2/ci-run.sh nova smoke test_stream_heap.py  # about 35 min for the 48 runs
```

(`ci-run.sh` itself never sets `NOVA_L2_R7_MAIN`: set it in your shell, as for the soaks; `ci-run.sh nova smoke <test ids>` runs
just those tests.) Without the flag the five tests (`..._on_main` for 2 and 1 streams, `..._on_this_change` for 2 and 1, and
`..._decision_rule`) skip with the reason shown by `-rA`; the single-run rows of `test_stream_heap.py` (the ladder and the held
rows) stay in the suite. With the flag but without the baseline image the tests fail, they do not skip.

## TLS tests (change `m6-tls-client`, tasks 3.1 and 3.2; L2 only)

`POST /debug/tls` of a test image opens one connection to a server on the host. The certificates and keys of
`fixtures/tls/` are test fixtures (`generate.sh`; a test image holds the two roots it was built with).

- `test_tls_client.py`: the scenarios of `tls-client` and `rfid-access` the emulator can show, about 6 min (and 2.5 min
  for the two cases below). The servers
  are in `tls_support.py`: OpenSSL (Python's `ssl`), and a TLS 1.3 server of raw bytes for what OpenSSL refuses to say.
  An `xfail` is a scenario `embedded-tls` 0.19.0 does not meet: a restart (design D1), an empty record or a ticket in
  clear passed over, or a Finished taken before the certificate.
- `test_tls_timing.py` and `test_tls_series.py`: the Off, the RAPI gap, core 0 and the stack during handshakes, on two
  cores and with the single-core image (`NOVA_L2_SINGLE_IMAGE`), about 8 and 4 min. Their times are not the board's:
  esp-emu computes faster.
- Two cases need a server that stops acknowledging and a link that dies, which esp-emu's `user` network cannot give.
  `NOVA_L2_TLS_STALL=1` runs them on a `tap` inside `unshare -Urn` (`tls_netns.py`): no root, but unprivileged user
  namespaces and `nft` are needed. GitHub's Ubuntu runners restrict those namespaces, so CI skips the two.

Not shown in the emulator: a generator that gives no bytes, a station that loses its association, and the release
image's settings (its route is checked by `test_hooks.py`).

```sh
export NOVA_L2_CHIP=esp32s3 NOVA_L2_HTTP=1 NOVA_L2_MQTT=1 NOVA_L2_SNTP=1 NOVA_L2_CONTROL=1 NOVA_L2_AUGMENT=1
export NOVA_L2_IMAGE=../../firmware/esp32/dist/nova-test-esp32s3.merged.bin      # built with NOVA_SNTP_PORT=12123
export NOVA_L2_SINGLE_IMAGE=../../firmware/esp32/dist/nova-test-single-esp32s3.merged.bin
NOVA_L2_TLS_STALL=1 .venv/bin/pytest -q -s test_tls_client.py test_tls_timing.py test_tls_series.py
```

## Update by download (change `m6-github-update`; L2 only)

A published version that the charger fetches and installs by itself. The images are A and B of the OTA tests;
`ci-run.sh` sets what the modules need.

| File | What | Minutes |
|---|---|---:|
| `test_download.py` | The version is installed, a cut is resumed, an Off, no memory for another connection | 5 |
| `test_download_restart.py` | Restart, factory reset, power cut at three moments, the empty record that restarts the unit | 6 |
| `test_download_hold.py` | With a simulated vehicle: charge in progress, user pause, load shedding without its readings, slot, badge, plug-in, two event streams, client gone, upload at the same time | 7 |
| `test_download_site.py` | Every answer that is not the one expected, on the first range, later and at the end; low heap, a setting that is not stored. "Without Internet" needs `NOVA_L2_TLS_STALL=1`: other resolvers than those of the host, in a mount namespace | 7 |
| `test_download_network.py` | Wi-Fi lost for 40 s, and for 70 s with and without a phone on the access point; the restart after a setup waits | 10 |
| `test_download_timing.py` | Figures on two cores and one: Off, RAPI gap, heap, stack, age of the hold (`artifacts/download-timing/figures.json`) | 12 |

`download_support.py` has:

- `published`, the tool that writes `0.0.0+vX.Y.Z` in the descriptor of a test image and seals it again: a build has a
  commit there, never a tag;
- `UpdateSite`, the site on the host, with a certificate under a test authority (RSA, or P-384). It can cut, refuse,
  slow down or give another answer;
- `use_site`: `POST /debug/update-site {"address","port","authority"}` of a test image sends the next downloads there.
  The name checked and the path stay those of the release.

`POST /debug/network-lost {"s":0..=300}` hides the stored network from the `wifi` task, which esp-emu cannot do. The
outage begins up to 10 s after the request, and `0` ends it.

The console of a test image has `hooks: handshake begins` (TCP is connected), `hooks: handshake over, <n> signatures`,
and `hooks: core 0 held for <ms> ms` after each computation of 100 ms or more.

## CI

Layout since `m1-firmware-integration` 8.6 (L2 evidence only, never hardware). Every job runs `tests/l2/ci-run.sh`, so
a CI result is reproducible locally with the same command.

| Workflow | Trigger | What it runs | Expected duration |
|---|---|---|---|
| `ci.yml` job `no-soak-in-ci` | every push and pull request | `tests/l2/check-no-soak.sh`: fails if a workflow, local action or `tests/l2/*.sh` (`ci-run.sh` included) mentions `NOVA_L2_SOAK`, `NOVA_L2_WEAR` or `NOVA_L2_R7_MAIN` outside a comment | seconds |
| `firmware.yml` (the push job: the repository has no pull requests in practice, and a `pull_request` run would save its own multi-GB build caches that no other ref can read) | push to `main` touching `firmware/`, `crates/`, `tests/l2/`, the relay, `nova-nvs`, `partitions/` | `release esp32`: lint, build with the size gate, `check-guard.sh`. `test esp32s3`: lint, build, **`ci-run.sh nova smoke-pr`** (scenarios 1, 2, 3 and 6, below). `emu esp32`: lint, build, `ci-run.sh nova smoke` (task 8.7, the 13 radio-free tests) | the smoke-pr itself took 3.5 min locally (7 tests, esp32s3); expect 15 to 30 min per job with warm caches, more on a cold build cache (timeout 75) |
| `nightly.yml` | cron 01:30 UTC (default branch) and manual dispatch | `test esp32s3`: `ci-run.sh nova build` (the image under test plus the single-core, hook-gated, `--fail-boot 10` and release images of `test_hooks.py`, `test_auth.py` and `test_image_validity.py`, and the OTA images A, B, f, g, e, M (the downgrade image, `no-handover-note`) and the fw-nostd foreign image of `test_ota*.py`) in one job, then the whole suite in 8 parallel jobs, **`ci-run.sh nova smoke-shard <i>/8`** (`shard.py` splits it by file, a new file is always included; the shard with `test_ui_smoke.py` also installs Playwright's Chromium); `emu esp32`: the same on the classic chip | in one job the suite had grown to 3 h 18 (348 tests, 2026-12-21), about 1 h 40 of it in `test_ota*.py`: an upload takes 34 s, the flash being emulated in real time. In shards: 42 min in all (2026-12-22: about 5 min of build, then 24 to 36 min per shard; balance `shard.py` from the `junit.xml` of each); timeouts 45 (build) and 75 (a shard) |
| `l2.yml` | manual dispatch only | the frozen M0 spikes (`fw-nostd`, `fw-std`, ESP32-S3, TLS) | as before |

`ci-run.sh nova smoke-pr` selects, in one list (`PR_SMOKE` in the script; a renamed test fails the run with "not found"):
scenario 1 `test_smoke_chain.py::test_scenario_cold_boot_resync_order`,
`::test_scenario_boot_lock_released_only_after_a_current_generation_target` and
`::test_scenario_rapi_gv_gs_roundtrip_through_relay`; scenario 2 `test_scenarios.py::test_scenario_plug_charge_unplug`;
scenario 3 `::test_scenario_user_limit_down_then_up`; scenario 6 `::test_scenario_link_cut_10s` and `::test_scenario_link_cut_90s`
(design D15 "As built" has the full map). The whole radio-free smoke of the classic chip stays in the push job because it takes seconds.

**Long soaks** (the `NOVA_L2_SOAK` and `NOVA_L2_WEAR` tests) **never run in CI, nightly included** (owner decision 2026-12-11): `test_isolation.py`, `test_pause_flood.py`, the 600 s churn
and the erase storm of `test_flash_churn.py`, `test_mqtt.py::test_scenario_ten_minutes_of_readings` (`NOVA_L2_SOAK=1`) and the wear run (`NOVA_L2_WEAR=1`) are manual local runs. No workflow and not
`ci-run.sh` sets either flag, so those tests skip there; `check-no-soak.sh` fails CI if one ever does. The one-off R7 comparison with `main` (`NOVA_L2_R7_MAIN=1`, above) is manual the same way (owner decision 2026-12-20).

Every workflow pins esp-emu, the simulator image (by digest, in `ci-run.sh`) and espup/Xtensa/espflash, and sets `NOVA_L2_STRICT=1` (a
missing image or tool fails instead of skipping). The tool cache (`l2-tools-...`) is shared by all three; `firmware.yml` and `nightly.yml`
share the build cache key `fw-<os>-<kind>-<chip>-<hash>`. **Artifacts**, uploaded on success and on failure:

| Artifact | Workflow | Content |
|---|---|---|
| `nova-esp32-update`, `nova-esp32-usb-first-install` (90 days) | `firmware.yml` | the release image named after its commit: the one for the Firmware page of Nova (OTA), and the full flash image for a first install by USB. Only when the build passed |
| `reports-release-esp32`, `reports-test-esp32s3`, `reports-emu-esp32` (30 days) | `firmware.yml` | `ci-out/size-report.txt` (one line per build from `build.sh` via `NOVA_SIZE_REPORT`, then `ls -l dist/`), and for the two smoke jobs `tests/l2/artifacts/` |
| `nightly-test-esp32s3-<i>-8`, `nightly-emu-esp32-1-1` (14 days) | `nightly.yml` | the same per shard, plus `junit.xml` (duration of each test); the whole of `tests/l2/artifacts/` |
| `nightly-build-<kind>-<chip>` (14 days) | `nightly.yml` | `build.log` and the size report |
| `l2-fw-nostd-esp32s3-tls`, `l2-fw-std-esp32s3-tls` (30 days) | `l2.yml` | `emu.log`, `relay.log`, `heap.txt`, `emu-host.log`, `relay.out` |

`tests/l2/artifacts/` holds, per test or fixture: `emu.log` (the firmware console), `relay.log` (every frame the relay forwarded, answered,
injected or dropped), `relay.out`, `emu-host.log`, the per-area logs and `figures` files, and `debug-stats.txt`: `GET /debug/stats` of the
unit, taken just before it is stopped (the `chain` fixture of `test_smoke_chain.py` on station images, and `chain_unit` of `test_reset.py`
for every scenario test; best effort, the reason is written when the unit does not answer). Flash image copies (`*.bin`) are not uploaded.

## Known simulator divergence

OpenEVSE_Emulator answers `$GG` with 4 fields (`$OK 0 240000 1 0`); the real controller sends 2
(`rapi_proc.cpp:772`, `"%ld %ld"` mA mV). Nova's typed parsers ignore extra trailing
fields (spec `rapi-protocol`, scenario "Extra trailing fields are ignored"), so the simulator
form decodes too.

## Host link run (`link_host.sh`)

`[NOVA_L2_AUGMENT=0|1] tests/l2/link_host.sh [repo root] [out dir]` runs the `rapi::link` state machine
on the host (`crates/rapi/examples/link_host.rs`) through `nova-rapi-relay --strict` to the pinned
simulator image: resync, target change, injected `$AB`, cut and recovery, with a check of every
emitted frame. Needs Docker and the relay venv. This verifies link logic at L2, not the ESP image.

The simulator has no `$GY`/`$SY`/`$SV`/`$SB`/`$FF`. `NOVA_L2_AUGMENT=1` (default) starts the relay with
`--augment`, which emulates them (and the boot-lock vflag in `$GS`/`$AT`, see the relay README), and the
example asserts the augmented behaviour: heartbeat available, `SY 30 6` only when `$GY` differs,
pulses every interval/3, `$SB` last in the resync, `$SV` accepted, never `SY 165`; the `$AB` is injected
with the relay's `reboot` command. `NOVA_L2_AUGMENT=0` keeps the bare simulator: the link must fail
closed (no pulse, no `$SB`). Augmented behaviour is a model of the controller (L2, relay code), not
the controller itself: real heartbeat and boot-lock behaviour stays L3.

## Host charger run (`charger_host.sh`)

`[NOVA_L2_AUGMENT=0|1] tests/l2/charger_host.sh [repo root] [out dir]` runs the charger core
(`evse_core::charger::Charger`: link, resolver, run state, minimum off time) on the host
(`crates/evse-core/examples/charger_host.rs`) through `nova-rapi-relay --strict` to the pinned simulator
image. Every frame is checked as it is sent (no `$SC n V` above the user limit handed in and the installer
maximum, no `$FD`/`$FC`/`$Z0`/`SY 165`, no `$FE`/`$SB` while Off), and each step checks its outcome. Exit 0
means every check passed. It takes about 6 min augmented and 4 min bare, because the 30 s minimum off time
(design D11) is a constant. The script fails if the simulator port never opens, and `NOVA_L2_TIMEOUT_S`
(default 900) bounds the host run, so a relay that never connects fails instead of hanging.

`NOVA_L2_AUGMENT=1` (default) steps:
1. resync, EV plugged (simulator API), charge at 16 A; `$SB` not before 60 s from Nova's start (owner decision Q5);
2. `SetMode(Off)` → `$FS` within 2000 ms and the simulator sleeping (its API reports 254); `SetMode(Normal)` →
   `$FE`, not before 60 s after the `$FS`;
3. limit 10000 mA → `$SC 10 V` within 2000 ms;
4. button owned (`$FF B 0` answered by the relay): `inject esp $AN 0` → `$FS`; a press 5 s later →
   `ResumeRefusedTooSoon`, no `$FE`; a press after the window → `$FE`;
5. relay `reboot lock` mid-charge → resync, `$SB` not before 60 s after the reboot (safety review 6.6 item 1),
   no `$FS`/`$FE`;
6. `cut 10` → down, resync, no `$FE`;
7. a sleep that Nova cannot explain (task 6.4): the simulator sleeps by itself (`POST /api/evse/disable`), then
   `cut 10` and `reboot lock`: a user pause, no `$FE`, simulator still sleeping.

`NOVA_L2_AUGMENT=0`: the heartbeat is unavailable, so Nova must fail closed: status "paused by Nova (gate)" with
the heartbeat gate closed, then no `$FE`, no `$SB`, no pulse across Off/Normal (waiting past the minimum off time
and the resume dwell before the `$AB`), an injected `$AB` and a cut. After
the `$AB` the simulator is still asleep and sends no `$AT 00`, so Nova holds a user pause (`m4-unlock-every-pause`
D1) and the status says so; the closed gate stays reported in `closed`.

Last run (2026-12-08, pinned simulator digest): exit 0 in both modes (36 checks augmented, 10 bare).

Limits (L2, not L3): the relay's `reboot` only sends `$AB` and resets the emulated heartbeat and boot lock;
the simulator itself keeps its state (asleep or charging) and sends no `$AT 00`, so a controller rebooting awake in 0x00, or asleep under its delay timer,
is not reproduced (covered at L1 by `crates/evse-core/tests/end_to_end.rs`). The emulated boot lock does not stop
the simulator from charging. The simulator has no delay timer and no local button: the autonomous-sleep stand-in
is `POST /api/evse/disable`, and button presses are injected `$AN` lines.

## OTA bootloader probe (m1-ota task 3.0, manual)

`ota_probe.py boot|rollback [--other blank|valid]` copies the merged image of Nova test image A, writes test image B (or the `fail-boot` image) into `ota_1` with a `New` `otadata` entry (sequence 2), boots it in esp-emu with `--save-state` and prints the bootloader and Nova log lines with `otadata` before and after. Result (esp32s3, the bundled espflash bootloader): boots, stays `New`, no rollback after a panic (design D7 of `m1-ota`). `--state new|undefined|invalid|<word>` seeds the new entry's state (the self-mark scheme: `undefined` boots, `invalid` is skipped, in favour of the previous slot or, with the other sector blank, `ota_0`). Images, all from `firmware/esp32` (version suffixes make the app descriptor versions differ; `--fail-boot <s>` panics `<s>` seconds after start, test kind only):

```sh
firmware/esp32/build.sh test esp32s3 --version-suffix a
firmware/esp32/build.sh test esp32s3 --version-suffix b
firmware/esp32/build.sh test esp32s3 --fail-boot 10 --version-suffix f
cd tests/l2 && python3 ota_probe.py boot --timeout 45s && python3 ota_probe.py rollback
```

Output goes to `artifacts/ota-probe/` (gitignored; blank `nvs`, no credentials). L2 only, never against a serial port.

`test_image_validity.py` also holds the self-mark scenarios (m1-ota design D7, esp32s3, `NOVA_L2_CONFIG=1`): `test_scenario_new_image_invalidates_itself_and_confirms_after_30_s` (the image booted from `ota_1` under an `Undefined` entry writes `Invalid` early, `Valid` at 30 s, state word only, no erase), `test_scenario_power_cut_in_the_first_30_s_returns_to_the_previous_image` (the saved flash after 15 s boots `ota_0`, which logs "the last update failed" and writes nothing), `test_scenario_crash_in_the_first_30_s_returns_to_the_previous_image` (needs `NOVA_L2_FAIL_BOOT_IMAGE`, the `--fail-boot 10` merged image that `ci-run.sh nova build` sets aside), `test_scenario_new_entry_without_a_rollback_bootloader_is_rewritten_invalid`, `test_scenario_access_point_without_its_page` (needs `NOVA_L2_NO_AP_PAGE_IMAGE`, the `force-ap-no-page` merged image that `ci-run.sh nova build` sets aside: an image whose access point serves no page is not confirmed, and the restart boots the previous one, `m6-ap-memory`), `test_scenario_no_previous_image_to_fall_back_to_is_not_invalidated` and `test_scenario_normal_boot_writes_nothing_to_otadata`.
