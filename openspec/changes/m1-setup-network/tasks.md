# Tasks

Agent routing:
- `esp-firmware-dev`: 0.1, 0.2, group 3 and group 4;
- the owner: 0.3 to 0.6 and group 7 (L3, 4 MB classic ESP32 board at 192.168.1.96, by OTA, with a real phone: Android and, if available, iPhone);
- `architect`: 0.7, plus a fresh `architect` for 0.8;
- `safety-reviewer`: 0.9 and 6.2;
- `rust-dev`: groups 1 and 2;
- `senior-dev`: 3.4 (the join sequence in the `wifi` task) and the code review of groups 2 and 3;
- `web-ui-dev`: group 5.

Every implemented group gets a read-only code review before its boxes are ticked: `senior-dev` for groups 2 and 3, `rust-dev` or `web-ui-dev` for the others.

Checks:
- Host tasks end with `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green.
- Firmware tasks end with `firmware/esp32/build.sh release esp32` (gate 1,172,864 B) and `build.sh test esp32s3` (gate 1,572,864 B) green, plus `build.sh test esp32` linking (core-0 floor). The firmware format check is run separately.
- UI tasks end with `cd web-ui && npm ci && npm run check && npm test && npm run build` green, the size line printed, and `git diff --exit-code firmware/esp32/ui` clean after the commit.

Tests are named after the spec scenario they check, e.g. `scenario_phone_probe_before_release`. Levels:
- [L1] host;
- [L2] esp-emu chain;
- [L3] hardware, run by the owner only; agents never tick L3;
- [review] a gate with no behaviour level.

## 0. Probes and gates before implementation

- [x] 0.1 Probe, L2 feasibility on esp-emu with a throwaway branch (not merged); results into design F11 and F30. Result (2026-12-17, esp-emu 1.5.0): UDP to 192.168.4.1:53 is not reachable (UDP `hostfwd` goes only through the station); a live join beside an access-point client works and the client stays; absent SSID → `NoAccessPointFound` (2.1 s), wrong password → `HandshakeTimeout` after 20.5–21.0 s, i.e. after `ATTEMPT_TIMEOUT` 20 s (F33): D5 step 3 needs a longer bound (0.7).
  - Can the harness send a UDP datagram to 192.168.4.1:53 through esp-emu's access-point path, like the TCP `hostfwd` of `test_http.py`?
  - Can Nova's station join esp-emu's `myssid` while a client is associated to Nova's access point, without the mode switch?
  - With a wrong password and with an absent SSID, which `DisconnectReason` does each give?
  - Does the access-point client stay associated?

  Verify: the four answers with log excerpts are in the design facts table [L2]
- [x] 0.2 Probe image for the bench, throwaway branch built as a `test esp32` image, installed by OTA.
  - **Access point and captive answers:**
    - the access point is forced up from boot beside the home station (as `m1-web-ui` probe 0.3), on a channel set by a debug route (1, 6 or 11);
    - DHCP announces 192.168.4.1 as DNS;
    - `edge-captive` answers in the `ap_dhcp` task;
    - the captive HTTP answers of D3, with the release table set by a stub of `POST /api/v1/setup/portal-done`;
    - a counter of captive answers per minute in `/debug/stats`.
  - **Live join** (D5): a debug route `POST /debug/join {ssid, psk}` that disconnects the station first, so it starts like a fresh setup.
  - **Follow test page:** `/probe.html` in `ui/` with the D7 no-cors check and navigation, the copy fallback and a log of each step on the page.
  - **Recorded in design F29 and F32:**
    - image size delta (release and test esp32);
    - core-0 margin with the access point's socket set moved to the heap;
    - `SocketStorage` slot size;
    - `ap_dhcp` future size;
    - a scratch host proptest of `edge_captive::reply` on arbitrary bytes (no panic, output ≤ 512 B, 10^6 cases).

  Verify: the image installs by OTA on a test unit and the figures are in the design [L1] **Result (2026-12-17): built from branch `probe-0-2` (tree 233ffc6, never merged), `test esp32` 1,126,576 B (+16,752 B) and `release esp32` 1,089,984 B (+12,800 B), figures in F29 and F32 (edge-captive +1,968 B, no panic over 10^6 cases, slot 352 B, core-0 margin 96 B → 2,816 B release); on esp-emu s3 the captive answers, the release table, `portal-done`, `/debug/join` (good, absent SSID, wrong password: 20.9 s then `wrong_password`) and `/debug/ap-channel` behave as designed (L2). The OTA install on the owner's unit is the first step of 0.3.**
- [x] 0.3 Owner, Android phone on the 0.2 image, mobile data **on**, then repeated with mobile data **off**. Record each item, the Android version and the browser:
  - Joining the access point opens the portal window by itself, on `/?portal`.
  - After the stub `portal-done` and a page load, the window closes by itself (F21), and the phone stays on the access point with no "no internet" notice and no switch to another network (F22).
  - Chrome then opens `http://192.168.4.1` (F23).
  - The copy action works in the portal window and in Chrome (F26).
  - The captive answers per minute with the phone idle on the access point.
  - The phone, left released for 5 min, stays associated.

  Verify: owner report with each item yes or no and timings [L3]
  **Run 2026-12-17 (owner, Android 17, Pixel 9, Chrome; 4 MB board on probe images 233ffc6 then 3009e08 with the request journal; agent read `/debug/probe` and `/debug/stats`).** Results, with mobile data on and off alike:
  - The portal window opens by itself on join (yes). Android probes `http://connectivitycheck.gstatic.com/generate_204` (answered 302 to `/?portal`) and opens TCP to port 443 constantly (152 attempts in about 6 min, all reset by the probe's sink).
  - After `portal-done` the release bit is set, but Android sends **no new HTTP probe** (none in the 2 min watched) and the window **does not close** (F21: no; it may have closed once on the very first try, never since). No "no internet" notice; the phone stays on the access point (F22: yes).
  - Chrome opens `http://192.168.4.1` (F23: yes); the copy action works in the window and in Chrome (F26: yes).
  - Idle on the access point: 0–4 HTTP and 2–18 DNS answers per minute (busiest minute 34 DNS); associated through 5 min idle (yes).
  - `nova-d9d8e8.local` opens in Chrome on the access point too: the phone asks Nova's DNS (unicast `A` query, answered 192.168.4.1), not mDNS (F27, AP side).
  - **Link tests in the portal window, before `portal-done`:** a plain link and `target="_blank"` load in the window itself. Every `intent://<host>/…#Intent;scheme=http;end` button (to 192.168.4.1, to the station address, with or without `package=com.android.chrome`) shows Android's page "the network requires opening an app — continue in the browser"; continuing flashes a "page unavailable" view, closes the portal window, marks the network connected and opens the browser on the right address. This is the upstream OpenEVSE approach (an "Open in browser" button on the first setup page).
  - Owner direction for 0.7: offer "Open in browser" (Android `intent:`) on the first portal page; do not rely on the window closing after `portal-done`; keep the address link, copy and `.local` as fallbacks.
- [x] 0.4 Owner, iPhone (if available), same items as 0.3: **No iPhone on the bench (owner 2026-12-17): moved to `v1-real-charger-validation` 5.2 (pre-release users). The design must hold for both answers of F28.**
  - the portal sheet opens on `/?portal`;
  - after the release, the sheet shows "Done" and the phone stays on the access point;
  - whether a link in the sheet can open Safari (F28);
  - the copy action works.

  Verify: owner report [L3]
- [x] 0.5 Owner, live join with the phone on the access point (0.2 debug route, run from a laptop on the access point or from the phone):
  - (a) home network on the access point's channel;
  - (b) access point set to another channel than the home network, so the join moves it;
  - (c) wrong password;
  - (d) absent SSID.

  For each, record:
  - the reason logged;
  - whether the phone drops and how long it takes to rejoin;
  - whether an open portal window closes;
  - whether a WebSocket and a keep-alive connection survive;
  - the time from the request to association and to an address.

  Verify: owner report plus the unit log (debug console stream) [L3]
  **Run 2026-12-17 (owner's Pixel 9 / Android 17 on the access point with `/probe.html`; 4 MB board on probe images 3009e08 then 12af271; home router on channel 6; step times from `/debug/probe`, read by the agent over the station):**
  - (a) and the station-side change (owner decision of 0.7): join of the home network requested from the station, which cuts the requester's own link: station disconnected in 5 ms, address gone after 251 ms, associated in 59 ms, address after 251 ms more, 574 ms from the start; same address; the requester reached the unit again about 1 s after the request. Phone on the access point: stayed associated, no gap on the page.
  - (b) access point moved 6 → 1 (`/debug/ap-channel`, station held): the phone stayed associated, the page saw about 4 s without answers (10–13 s in an earlier run). Then, with the access point on 1, a failed join restored the home station on channel 6, so the access point moved 1 → 6: the phone stayed associated, no gap reported. A join that moves the access point on purpose ("Join stored network" after the move) was not run.
  - (c) wrong password: `FourWayHandshakeTimeout` → `wrong_password` after 6.7 s (from the station) and 7.1 s (from the phone, access point on 1); the previous network restored and associated 0.7 s later; the phone stayed associated. On esp-emu it was `HandshakeTimeout` after 20.9 s (F33): the 30 s bound holds both.
  - (d) absent SSID: `NoAccessPointFound` → `not_found` after 2.1 s (both runs); restored and associated within 0.1 s; the phone stayed associated.
  - Not measured: whether an open portal window closes on a join, and WebSocket/keep-alive survival (the probe page polls `/api/v1/info` over HTTP only); both go to group 7 with the real flow. The probe page's "Read step log" showed "nothing new" after a join (page bug, the unit log had the steps).
- [x] 0.6 Owner, follow test, with `/probe.html` open in the phone's browser over the access point, then `POST /installer/restart`. Record:
  - whether the phone returns to the home network;
  - whether the page navigates to the station address, and after how long from the tap;
  - whether the station address after the restart equals the one shown before it;
  - any Chrome permission prompt (F25);
  - whether `http://<hostname>.local` resolves on each phone, on the home network (F27).

  Run on Android Chrome and, if available, iOS Safari. Verify: owner report [L3]
  **Run 2026-12-17 (owner, Pixel 9 / Android 17 / Chrome, `/probe.html` opened at `http://192.168.4.1`, follow started; 4 MB board on probe image 12af271, whose access point comes back after a restart; restart from the agent's PC):**
  - The station address after the restart equals the one shown before (`192.168.1.96`); the unit answered about 5 s after the restart.
  - Run 1: during the restart the phone left the access point for the home network by itself; Chrome (foreground, screen on) reloaded the page from `192.168.4.1`, which failed with "connection interrupted": the follow script was lost and the page never navigated.
  - Run 2: the phone rejoined the access point after the restart; the owner then forgot the access point: the page stayed alive, its no-cors check answered and it navigated to `http://192.168.1.96` almost at once after the network change.
  - No Chrome permission prompt in either run (F25).
  - `http://nova-d9d8e8.local` resolves on the home network (F27) and, through Nova's DNS, on the access point too (0.3).
  - For 0.7: the follow works when the page survives the network change but can be lost if the phone changes network during the restart, so the page must show the station address and the `.local` name before the restart (as upstream does), with the follow as a bonus. iOS Safari goes to `v1-real-charger-validation` 5.2.
- [ ] 0.7 Fold 0.1–0.6 into the design: facts table statuses; D4 and D7 (release moment, portal-window flow); the D5 reason mapping; the D6 delay if the owner answered Q1; the D8 figures. If 0.5 shows the live join breaks the setup beyond recovery, switch D5 to its fallback (c) and update the spec deltas. Verify: `openspec validate m1-setup-network --strict` and no "unverified" row left that a decision rests on [review]
  - **Owner decision 2026-12-17 (fold in here):** a Wi-Fi change made through the station also applies without a restart, as the upstream firmware does; design D7 "Settings Wi-Fi section" and its "applies at the next restart" path through the station are replaced. The design must say how the page learns the outcome when the change cuts its own link (the unit joins the new network, or falls back to the old one and then to its access point), and what is stored when the new network fails. The interim "Restart now" button is `m1-web-ui` task 10.8.
  - **"Open in browser" on the first portal page (owner 2026-12-17, from the 0.3 run):** Android uses `intent://<host>/…#Intent;scheme=http;end` (verified on Android 17, 0.3). iOS gets the upstream equivalent: navigate the captive sheet to a page the captive check answers as "Success" (upstream gui-nightshift `steps/Welcome.svelte` uses `/success.html`), which ends the sheet into Safari: found and checked on iPhone by the owner with the upstream firmware (the owner wrote the upstream gui-v2 and this Android/iOS trick); not yet checked with Nova (no iPhone on the bench), so the design keeps the address link, copy and `.local` on iOS whatever the answer, and `v1-real-charger-validation` 5.2 checks it with pre-release users.
- [ ] 0.8 Design review by a fresh `architect`: coherence with `m1-firmware-integration` D10–D14, `m1-api-v1` D9 and D11, and `m1-web-ui` D2, D7 and D10; missing cases; feasibility on the classic chip (statics, heap, sockets). Verify: findings answered in the design [review]
- [ ] 0.9 Safety-reviewer gate on the design and spec deltas:
  - the Host allow-list exception (D3) and the argument that the `m1-api-v1` D9 guarantee holds;
  - the wildcard DNS;
  - the unauthenticated `portal-done`;
  - the access point kept up to 300 s after a join, with the default password possible;
  - the unattended restart (D6);
  - the join route's access rules.

  Verify: PASS, or findings fixed and re-passed [review]

## 1. API contract and pure decisions (`crates/api`, `api/openapi.yaml`)

- [ ] 1.1 `api/openapi.yaml`:
  - `POST /api/v1/installer/wifi-join` (body, 202 `{join}`, 400, 401, 403, 404, 409, 422, 503 `busy`);
  - `POST /api/v1/setup/portal-done` (204, 403, 404, 415);
  - `info.network.join` (`{join, state, reason}` or null).
  
  Each with the scenario examples; `api_version` unchanged. Verify: `api/check.sh` green [L1]
- [ ] 1.2 `api::captive::dns_reply` over `edge-captive` (`default-features = false`; add the one-line dependency justification of D2 to `crates/api/Cargo.toml`). Tests: `scenario_probe_host_lookup`, `scenario_ipv6_lookup`, `scenario_malformed_query`, and a proptest on arbitrary bytes for I5 (no panic, length ≤ 512, every A answer 192.168.4.1). Verify: host gate [L1]
- [ ] 1.3 `api::captive::classify(interface, method, host, path, released)` with the fixed answers of D3 (static bytes, `no-store`, `close`). Tests:
  - every scenario of the `http-server` requirement "The access point sends foreign hosts to the setup page";
  - "Rebinding host on the UI" and "Foreign host on the UI through the access point";
  - a proptest for I1, I2 and I3 over methods, paths (including `/api/`, `/debug/`, probe paths, `/`, percent-encoded variants) and hosts (allowed, foreign, missing, trailing dot, over-long).

  Verify: host gate [L1]
- [ ] 1.4 `api::captive::ReleaseTable`: 4 entries keyed by lease address; `release(addr)`, `is_released(addr)`, `clear()`. Tests: `scenario_android_probe_after_release`, `scenario_apple_probe_after_release`, `scenario_another_phone_not_released`, `scenario_released_phone_requests_another_foreign_page`, `scenario_access_point_restarted`, and I4. An address outside `.2`–`.5` is never marked. Verify: host gate [L1]
- [ ] 1.5 Routes in `api::route`:
  - `wifi-join` (installer session, body checked by the `installer/system` rules for `wifi_ssid` and `wifi_psk`, interface access point only, else 404);
  - `setup/portal-done` (no session, interface access point only, else 404, JSON body `{}`).

  The refusal precedence is that of every installer route. Tests: every scenario of `local-api` "Setup join route" and "Portal release route", and I6. The join body type never formats its password (I13). Verify: host gate [L1]
- [ ] 1.6 `info.network.join` in the info renderer, with the worst-case info document re-measured against the frame buffer. Tests: `scenario_outcome_of_a_wrong_password`, `scenario_a_later_join` (I9), `scenario_join_succeeded`. Verify: host gate, worst-case figure recorded in design D8 [L1]

## 2. Join gate and policy (`crates/config::wifi`)

- [ ] 2.1 Join admission beside the scan gate: `busy` while a scan, a join or a station attempt runs; a numbered request; the outcome state machine `joining` → `joined` | `failed(reason)`. A join may not start during a scan's cool-down only if probe 0.1 or 0.5 shows the radio needs it. Tests for the `busy` cases and numbering. Verify: host gate [L1]
- [ ] 2.2 `WifiPolicy::setup_joined(now)`: SSID present, link up, access point kept (`station_connected` no longer switches to station only while kept), `restart_due_ms = now + 300_000`, reset by a later success. A failed join leaves the policy unchanged; a station that was up is reported lost. Tests:
  - a proptest of I10 (next attempt time unchanged by a failed join, as for a scan);
  - I11 (restart due once, at most 300 s after the last success);
  - `scenario_access_point_kept_after_a_setup_join`;
  - `scenario_stored_network_retries_unchanged`;
  - `scenario_nobody_finishes_the_setup`;
  - `scenario_restart_requested_earlier` (the deadline is RAM and is gone after a restart).

  Verify: host gate [L1]
- [ ] 2.3 Sans-IO join sequence (D5 steps 1–7) as a pure driver over a radio and store trait used only by its test and the firmware glue. It covers the steps, their bounds and the reason mapping, with the `DisconnectReason` → reason table taken from 0.1 and 0.5. Tests:
  - `scenario_right_password`, `scenario_wrong_password`, `scenario_network_not_in_range`, `scenario_store_fails_after_association`;
  - I7 (no store before association and address);
  - I8 (a refused store always disconnects);
  - every timeout path.

  Verify: host gate [L1]

## 3. Firmware glue (`firmware/esp32`)

- [ ] 3.1 `ap_dhcp.rs`: `ServerOptions::dns = [AP_ADDRESS]`; the DNS loop in the same task (`select` with the DHCP server), on a UDP socket whose buffers are heap boxes made at boot, with TTL 10 s, calling `api::captive::dns_reply`. `net.rs`: the access point's `StackResources<6>` from a heap box made at boot, not a `StaticCell`. Verify: firmware gates, `build.sh test esp32` links, and the core-0 margin before and after recorded in design D8 [L1]
- [ ] 3.2 `http.rs`, access-point connection tasks only:
  - read the peer address (`remote_endpoint`) at accept;
  - on a request, call `api::captive::classify` before the guard and write its answer;
  - the release table is a heap box made at boot, cleared when `wifi::ap_running()` falls or `wifi::ap_clients()` reaches 0.

  The station path is unchanged (I1, I6). Verify: firmware gates [L1]
- [ ] 3.3 The `portal-done` and `wifi-join` handlers. The join mailbox follows the scan pattern (heap box at boot, depth 1, numbered, `busy` at once, withdraw on cancellation before it is taken). The 202 comes once the `wifi` task has taken the request. Verify: firmware gates [L1]
- [ ] 3.4 `wifi.rs`: run the 2.3 driver in the `wifi` task (sole radio owner):
  - candidate configuration in the same mode;
  - `connect_async` within `ATTEMPT_TIMEOUT`;
  - address polled on the station stack;
  - store through `installer::stage_system` under the PUT lock;
  - restore on failure; credentials replaced on success;
  - `restart::request()` at `restart_due_ms`;
  - `info.network.join` published in atomics, as the station view is.

  The password is never logged. Verify: firmware gates [L1]
- [ ] 3.5 `/debug/stats` gains the captive answer count (test images only). A `test-hooks` override of the 300 s delay (`POST /debug/join-restart-delay {s}`, 5–300) for 4.4. Verify: firmware gates [L1]
- [ ] 3.6 Size and memory after groups 1–3, in design D8: release and test esp32 image sizes and headroom; core-0 margin (release, test, emu esp32); heap free at boot on the esp32s3 L2 image with the access point up. Verify: figures recorded [L1, L2]

## 4. Emulated tests (`tests/l2`, per probe 0.1)

- [ ] 4.1 `test_captive.py`, through the access point and through the station:
  - "Phone probe before release", "Address typed in a browser", "API path under a foreign host", "Write under a foreign host", "Foreign host through the station", "Missing Host";
  - "Foreign host on the UI through the access point" and "Rebinding host on the UI" (I1, I2, I3, I6).

  Verify: green on `L2_CHIP=esp32s3` [L2]
- [ ] 4.2 Release: "Phone releases the portal", "Release through the station", "Release from a foreign origin", "Android probe after release", "Apple probe after release", "Access point restarted" (I4). Verify: green [L2]
- [ ] 4.3 Join against esp-emu's `myssid`: "Join accepted", "Join through the station", "Join while a scan runs", "No session", "Wrong password", "Network not in range", "Right password" (the stored record read back through `GET installer/system`; `info.network.station` and `join`), "Outcome of a wrong password", "A later join". The console is scanned for the test passwords (I13). If 0.1 found UDP 53 reachable, the DNS scenarios run here too, else they stay L1 and L3. Verify: green [L2]
- [ ] 4.4 "Nobody finishes the setup" with the 3.5 delay override at 10 s (one restart, the station joined after it, the access point down) and "Restart requested earlier" (no second restart). Verify: green [L2]

## 5. First-run UI (`web-ui`)

- [ ] 5.1 Portal window (D7): `?portal` detection; the welcome choice "Continue in my browser" or "Continue here"; `portal-done` sent once, then navigation to `/?portal&released`; the copy action with its `execCommand` fallback and a selectable address. Tests: `scenario_portal_window_on_a_fresh_unit`, `scenario_continue_in_the_browser`, `scenario_copy_without_a_secure_context`. Verify: UI checks [L1]
- [ ] 5.2 Wi-Fi step and the Settings Wi-Fi section through the access point use `wifi-join`; through the station, `PUT installer/system` as before. "Connecting…" until the own join number ends. Messages per reason, with the password field cleared after sending (`web-ui` "Credentials do not linger"). Tests: `scenario_wrong_wi_fi_password_during_setup`, `scenario_network_changed_through_the_station`, a test that a `joined` from another join number is ignored. Verify: UI checks [L1]
- [ ] 5.3 Resume on the access point after a join: the end page without login, with the PIN asked only for the restart. Tests: `scenario_fresh_unit` (end page before any restart), `scenario_portal_window_reopened_after_the_join`, `scenario_reload_mid_setup` unchanged (I9 on the UI side). Verify: UI checks [L1]
- [ ] 5.4 End page and follow:
  - station address first, `.local` second;
  - "Open Nova on my network" sends the restart;
  - the no-cors check every 2 s, navigation only after an answer;
  - the 60 s hint, with checking continuing.

  Tests: `scenario_back_on_the_home_network` and `scenario_phone_does_not_return_to_the_home_network` with a fake fetch (I12). A Playwright test serves the page from one origin and the "new address" from a second one that starts answering after a delay; the page navigates only then. Verify: UI checks [L1]
- [ ] 5.5 FR and EN strings for every new text; the accessibility checks of `m1-web-ui` hold (focus order, contrast). Verify: UI checks [L1]
- [ ] 5.6 Bundle rebuilt into `firmware/esp32/ui/`, UI gzip figures recorded in design D8, the 92,160 B budget held. Verify: UI checks, then `build.sh release esp32` green [L1]

## 6. Reviews and wrap-up

- [ ] 6.1 Code reviews of groups 1–5 as routed above; findings fixed. Verify: each review PASS recorded in this file [review]
- [ ] 6.2 Safety-reviewer on the diff: the captive path in `http.rs` and `api::captive`, the join sequence, the restart deadline, the routes' access rules. Verify: PASS [review]
- [ ] 6.3 `tests/l2/README.md` and `firmware/esp32/README.md` describe the captive portal, the join and the debug overrides. Verify: docs updated [review]

## 7. Hardware validation (owner, L3)

- [ ] 7.1 Fresh unit (factory reset), Android phone, mobile data on:
  - the portal window opens by itself;
  - "Continue in my browser", then the setup in Chrome;
  - the join succeeds on the home network;
  - "Open Nova on my network" lands on the station address with nothing typed.

  Record the times and whether any step needed typing. Verify: owner report [L3]
- [ ] 7.2 Same as 7.1 with "Continue here" in the portal window: the end page shows the address with a working copy action, and the unit is reachable at the copied address after the restart. Verify: owner report [L3]
- [ ] 7.3 Wrong password, then the right one, in the Wi-Fi step: the refusal is shown on the access point, nothing is stored (the unit comes back on the access point after a restart), and the second try succeeds. Verify: owner report [L3]
- [x] 7.4 iPhone (if available): 7.1 with Safari. Verify: owner report [L3] **Moved to `v1-real-charger-validation` 5.2 (owner 2026-12-17: no iPhone on the bench).**
- [ ] 7.5 Configured unit with its network switched off: the fallback access point after 60 s opens the portal window; a join to another network succeeds through the access point and the unit lands there. Verify: owner report [L3]
- [ ] 7.6 Free heap and the `/debug/stats` captive answer count with a phone idle on the access point for 10 min; the unit stays responsive through the station afterwards. Verify: owner report with figures [L3]
