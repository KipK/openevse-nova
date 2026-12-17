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

Tests are named after the spec scenario they check, e.g. `scenario_phone_probe`. Levels:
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
- [x] 0.7 Fold 0.1–0.6 into the design: facts table statuses; D4 and D7 (release moment, portal-window flow); the D5 reason mapping; the D6 delay if the owner answered Q1; the D8 figures. If 0.5 shows the live join breaks the setup beyond recovery, switch D5 to its fallback (c) and update the spec deltas. Verify: `openspec validate m1-setup-network --strict` and no "unverified" row left that a decision rests on [review]
  - **Owner decision 2026-12-17 (fold in here):** a Wi-Fi change made through the station also applies without a restart, as the upstream firmware does; design D7 "Settings Wi-Fi section" and its "applies at the next restart" path through the station are replaced. The design must say how the page learns the outcome when the change cuts its own link (the unit joins the new network, or falls back to the old one and then to its access point), and what is stored when the new network fails. The interim "Restart now" button is `m1-web-ui` task 10.8.
  - **"Open in browser" on the first portal page (owner 2026-12-17, from the 0.3 run):** Android uses `intent://<host>/…#Intent;scheme=http;end` (verified on Android 17, 0.3). iOS gets the upstream equivalent: navigate the captive sheet to a page the captive check answers as "Success" (upstream gui-nightshift `steps/Welcome.svelte` uses `/success.html`), which ends the sheet into Safari: found and checked on iPhone by the owner with the upstream firmware (the owner wrote the upstream gui-v2 and this Android/iOS trick); reported to work on macOS too (owner 2026-12-17, Q7 revised), so the Apple branch covers the Mac; not yet checked with Nova (no iPhone or Mac on the bench), so the design keeps the address link, copy and `.local` on iOS whatever the answer, and `v1-real-charger-validation` 5.2 checks it with pre-release users.
  - **Result (architect, 2026-12-17):** design facts F9–F11, F20–F23, F25–F30, F33–F34 set from 0.1–0.6, new rows F35–F40 (the `intent:` escape, the Apple escape, join timings, the follow, the 202 before a station-side disconnect, what 0.5 did not measure); every row still unverified names its later task (4.2, 7.x, `v1-real-charger-validation` 5.2) and the design holds either way. Decisions changed: D4 no portal release (`portal-done`, the release table and the "internet OK" answers removed: Android never re-probed, F21); D5 the join serves both interfaces, waits 1 s before cutting its own link through the station, connect bound 30 s, reason mapping verified; D6 the 300 s restart only after a join made with the access point up; D7 "Open in browser" on the first portal page, the station-side outcome rules (I14), address and `.local` before the restart, follow as a bonus; D8 figures from F29 and F32. Spec deltas and groups 1–7 updated (1.4 removed, 4.2 now the station-side join, 7.7 new); the not-measured items of 0.5 are in 7.1, 7.2, 7.5 and 7.7. Owner questions Q4 and Q5 in the design. `openspec validate m1-setup-network --strict` passes [review]
  - **Owner answers folded (architect, 2026-12-17):** Q4 no: `PUT installer/system` loses `wifi_ssid` and `wifi_psk` (a PUT that carries one gets 400 `invalid_body`, the unknown-field rule; GET keeps reporting `wifi_ssid` and `wifi_psk_set`); the join is the only way to set the station network; new invariant I15 (a PUT keeps the Wi-Fi pair, a join keeps the other fields). Q5 yes: the UI picks the escape link from the user agent. Deltas: `local-api` MODIFIED "Installer system resource applies at restart" and ADDED "The Wi-Fi join body follows the configuration rules"; `network` "Station uses the stored Wi-Fi settings"; `web-ui` MODIFIED "Credentials do not linger in the browser". The code, tests and docs that use the PUT Wi-Fi fields are listed in 1.7, 4.5 and 5.7.
- [x] 0.8 Design review by a fresh `architect`: coherence with `m1-firmware-integration` D10–D14, `m1-api-v1` D9 and D11, and `m1-web-ui` D2, D7 and D10; missing cases; feasibility on the classic chip (statics, heap, sockets). Verify: findings answered in the design [review]
  **Result (architect, 2026-12-17): design section "Review 0.8", findings R1–R13, all answered.** High: R1 the `m1-config` rule "system settings apply at the next restart" contradicted the join (new `config` delta); R2 the 10 s completion timeout could leave the new network stored and the old one joined (now: no outcome and a restart; `Busy` retried; `SYSTEM_RESULT` reset per attempt). Medium: R3 an absent `wifi_psk` offered the stored password to another SSID (now 422, I17); R4 join admission and the scan cool-down, UI retry on `busy` (I16); R5 the 2 s bound on the take; R6 the lost-202 rule (`n_prev + 1`, I14); R7 the `wifi` task future in the core-0 budget. Low: R8–R11, R13. Owner question R12 answered (F45, D7 options): the station address cannot be reached through the access point with the current stacks; the `.local` escape is Q6. Open owner questions Q6, Q7. Facts F43–F46 added; deltas `local-api`, `network`, `web-ui` and `config` updated; tasks 1.5, 2.1, 2.3, 3.1, 3.3, 3.4, 4.3, 5.2, 7.1, 7.6 updated [review]
- [x] 0.9 Safety-reviewer gate on the design and spec deltas: **PASS 2026-12-17** (first pass: FIX, findings S1–S7, folded in 99d1220; re-pass: PASS, three low wording/test fixes folded: the 4.4 store delay at 5000 ms, 3.4 deadline restart `request_unattended()`, the D6/proposal exposure bound).
  - the Host allow-list exception (D3) and the argument that the `m1-api-v1` D9 guarantee holds;
  - the wildcard DNS;
  - the removal of the portal release (D4: no unauthenticated route is added);
  - the access point kept up to 300 s after a join, with the default password possible;
  - the unattended restart (D6);
  - the join route's access rules, on both interfaces;
  - the join through the station: the comms-loss window (0.6 s on success, up to about 63 s plus the reconnection on failure) and the restore to the previous network.

  Verify: PASS, or findings fixed and re-passed [review]

## 1. API contract and pure decisions (`crates/api`, `api/openapi.yaml`)

- [x] 1.1 `api/openapi.yaml`:
  - `POST /api/v1/installer/wifi-join` on both interfaces (body, 202 `{join}`, 400, 401, 403, 409, 422, 503 `busy`);
  - `info.network.join` (`{join, state, reason}` or null, reasons `not_found`, `wrong_password`, `no_address`, `not_saved`, `failed`);
  - `PUT /api/v1/installer/system` (owner answer Q4): `wifi_ssid` and `wifi_psk` leave the update schema (`openapi.yaml` l.3171-3211; `required` loses `wifi_ssid`), the operation text and examples at l.1033-1082 lose the Wi-Fi fields and the "Wi-Fi password kept" example, a "Wi-Fi fields refused" 400 example is added; the GET document (l.3140-3161) keeps `wifi_ssid` and `wifi_psk_set`.

  Each with the scenario examples; `api_version` unchanged. Verify: `api/check.sh` green [L1] **Result: `wifi-join` path, `WifiJoinRequest`/`WifiJoinAccepted`, `JoinInfo` in `NetworkInfo.join` (required, nullable), PUT system without Wi-Fi fields and its 400 example; `api/check.sh` green (286 examples).**
- [x] 1.2 `api::captive::dns_reply` over `edge-captive` (`default-features = false`; add the one-line dependency justification of D2 to `crates/api/Cargo.toml`). Tests: `scenario_probe_host_lookup`, `scenario_ipv6_lookup`, `scenario_malformed_query`, and a proptest on arbitrary bytes for I5 (no panic, length ≤ 512, every A answer 192.168.4.1). Verify: host gate [L1] **Result: `edge-captive` 0.8.1 wrapped; a datagram with QR set gets no answer; 4 scenario tests + 2 proptests (I5).**
- [x] 1.3 `api::captive::classify(interface, policy, method, host, path)` with the fixed 302 answers of D3 (static bytes, empty body, `no-store`, `close`). Tests:
  - every scenario of the `http-server` requirement "The access point sends foreign hosts to the setup page";
  - "Rebinding host on the UI" and "Foreign host on the UI through the access point";
  - the device address per interface (design D3, safety review 0.9 S4): a pure `api::guard` helper that picks 192.168.4.1 for the access point (while it is up) and the station address for the station; tests for I19 and the `local-api` scenario "Access point address through the station";
  - a proptest for I1, I2, I3 and I6 over interfaces, methods, paths (including `/api/`, `/debug/`, probe paths, `/`, percent-encoded variants) and hosts (allowed, foreign, missing, trailing dot, over-long): no answer ever has a body, and none is a 2xx.

  Verify: host gate [L1] **Result: `classify` takes the interface's `HostPolicy` (built by `HostPolicy::for_interface`, 192.168.4.1 on the access point, the station address on the station); scenario tests and proptests for I1, I2, I3, I6, I19.**
- 1.4 Removed by 0.7: no portal release table (design D4).
- [x] 1.5 The `wifi-join` route in `api::route`: installer session, on both interfaces, body checked by the configuration rules (`config::validate` `check_ssid`, `check_psk`), over-long values 400 by the bounded types; the route returns the interface with the request so the glue can set `via_station`. The refusal precedence is that of every installer route. An absent `wifi_psk` is accepted only when `wifi_ssid` equals the stored SSID, else 422 `invalid_field` `wifi_psk` (design R3). Tests: every scenario of `local-api` "Wi-Fi join route" that is L1 ("Join accepted", "No session"), every scenario of "The Wi-Fi join body follows the configuration rules" ("Invalid SSID", "Short password"), "The Wi-Fi join route refuses while the radio is busy" ("Join while a scan runs") and "The stored Wi-Fi password is reused only for the stored network" (I17), and I13 (the join body type never formats its password). Verify: host gate [L1] **Result: `api::wifi_join::admit` (returns `JoinRequest` with the interface, `via_station()`), `config::validate_wifi_join`, `stage_wifi_join`; scenario tests and an I17 proptest in `tests/handlers/wifi_join.rs`; the busy scenario is tested with a fake mailbox (the decision itself is 2.1/3.3).**
- [x] 1.6 `info.network.join` in the info renderer, with the worst-case info document re-measured against the frame buffer. Tests: `scenario_outcome_of_a_wrong_password`, `scenario_a_later_join` (I9), `scenario_join_succeeded`. Verify: host gate, worst-case figure recorded in design D8 [L1] **Result: worst info frame 914 B (844 B before), in D8; `api::state::{JoinView, JoinReason}`.**
- [x] 1.7 `PUT installer/system` without Wi-Fi fields (owner answer Q4, design D5):
  - `crates/api/src/dto.rs:152-166` `InstallerSystemUpdate` loses `wifi_ssid` and `wifi_psk` (so `deny_unknown_fields` refuses them with 400 `invalid_body`);
  - `crates/api/src/route.rs:117-132,450-465` builds a settings-only update; `crates/api/src/installer.rs:412-429` `stage_system` merges at staging time: a PUT keeps the stored Wi-Fi pair, a join (2.3) replaces only the Wi-Fi pair; `keep_psk` goes away from the PUT path;
  - `config::validate` and the `system` record are unchanged (the join still stores both fields).

  Tests to rewrite: `crates/api/tests/handlers/installer_system.rs` (l.19-20, 76-124, 229-235: password kept, cleared, set through PUT become the scenarios "Wi-Fi fields refused" and "Wi-Fi network kept"), `crates/api/src/route/tests.rs` (l.170, 408-436, 445, 482-510, 801), `crates/api/src/installer_auth/tests.rs:1889-1919`, `crates/api/tests/handlers/revision.rs:103` (bodies without `wifi_ssid`); `crates/api/tests/handlers/contract.rs:425-439` (GET) stays. New: `scenario_wi_fi_fields_refused`, `scenario_wi_fi_network_kept`, and a proptest of I15 over the two orders of a PUT and a join store (`scenario_put_and_join_in_either_order`). The secret redaction tests that use `wifi_psk` in a PUT body move to the join body (I13). Verify: host gate, `api/check.sh` green [L1] **Result: PUT document has no Wi-Fi field; `stage_system` always keeps the stored pair, `stage_wifi_join` replaces only it; proptest over put/join sequences with refused writes; `api/check.sh --require-samples` green (243 samples).**

  Safety self-check of group 1 (owner rule 2026-12-13; the group touches authorization, the system record and the Host guard):
  1. Check then use: OK, the stored-SSID test of `wifi_join::admit` is only an early answer; the use-time check is the `wifi` task's at the take (I17, S2, 2.3). `stage_system` and `stage_wifi_join` read the stored record and stage in one synchronous call.
  2. Await points: N/A, `crates/api` is sans-IO; the waits (2 s take, 1 s grace) belong to groups 2 and 3.
  3. Cancellation and drop: OK, a dropped `JoinRequest` starts nothing (the 202 comes from the take); its password is moved, not cloned, and is wiped on drop once `Secret` has its `Drop` (group 2).
  4. Partial failure: OK, a staged write is all-or-nothing in the manager (F15); a refused or lost write leaves the stored record (tests `a_join_store_changes_only_the_wifi_pair`, the I15 proptest).
  5. Time and ordering: OK, no clock here; a PUT and a join store in either order keep each other's fields because the merge is made at staging time.
  6. Invariants with tests: I1, I2, I3, I5, I6, I19 (`captive/tests.rs`), I9 (`handlers/ws.rs`), I13 (`route/tests.rs`, `installer_auth/tests.rs`), I15 (`handlers/installer_system.rs`), I17 early check (`handlers/wifi_join.rs`).

## 2. Join gate, policy and sequence (`crates/config::wifi`)

- [x] 2.1 Join admission beside the scan gate, with a published join flag of its own (design D5 "Admission", R4): `busy` while a scan, a join, a station attempt or a radio retry runs, or while `connect_hold_until_ms` holds (the scan cool-down); the 3 s scan spacing does not refuse a join; a numbered request; the outcome state machine `joining` → `joined` | `failed(reason)`. Tests for the `busy` cases (including a join 1 s after a completed scan: admitted; a join inside the cool-down: refused, I16) and numbering. Verify: host gate [L1] **Result (2026-12-17): `ScanGate::join_idle/admit_join/join_ended`, `JoinMailbox` (numbered, I16 tests) [L1].**
- [x] 2.2 `WifiPolicy::setup_joined(now)`: SSID present, link up, access point kept (`station_connected` no longer switches to station only while kept), `restart_due_ms = now + 300_000`, reset by a later success. A join that succeeds with the access point down uses `station_connected` and schedules nothing. A failed join leaves the policy unchanged; a station that was up is reported lost (`station_failed`). Tests:
  - a proptest of I10 (next attempt time unchanged by a failed join, as for a scan);
  - I11 (restart due once, at most 300 s after the last success with the access point up; none with it down);
  - `scenario_access_point_kept_after_a_setup_join`;
  - `scenario_station_side_join_needs_no_restart`;
  - `scenario_stored_network_retries_unchanged`;
  - `scenario_nobody_finishes_the_setup`;
  - `scenario_restart_requested_earlier` (the deadline is RAM and is gone after a restart).

  Verify: host gate [L1] **Result (2026-12-17): `WifiPolicy::setup_joined/join_succeeded/join_failed/take_restart_due/restart_requested`, I10 and I11 proptests [L1].**
- [x] 2.3 Sans-IO join sequence (D5 steps 1–7) as a pure driver over a radio and store trait used only by its test and the firmware glue, with a virtual clock. It covers the 1 s grace for a join through the station, the step bounds (connect 30 s, address 15 s, lock 5 s, completion 10 s) and the reason mapping of D5 (F11: `NoAccessPointFound` → `not_found`; `AuthenticationFailed`, `HandshakeTimeout`, `FourWayHandshakeTimeout` → `wrong_password`; timeout and others → `failed`). Tests:
  - `scenario_right_password`, `scenario_wrong_password`, `scenario_network_not_in_range`, `scenario_store_fails_after_association`, `scenario_wrong_password_through_the_station`;
  - a `HandshakeTimeout` at 20.9 s gives `wrong_password` (F33), a connect still pending at 30 s gives `failed`;
  - I4 (no disconnect before 1 s after the take, through the station; none of that delay on the access point);
  - I7 (no store before association and address);
  - I8 (a refused store always disconnects; a failure restores the previous credentials, never the candidate);
  - store (R2): a manager `Busy` retried within the 5 s window and the result slot reset before each staging attempt (a stale verdict delivered between two attempts is never read as the join's); no verdict in 10 s → no outcome published, a restart requested, no restore; exactly one staging call per successful join ("Power cut during a join": the record's atomicity is `m1-config`'s, F15); `scenario_store_verdict_lost`;
  - I17 (the stored password is used only for the stored SSID), including a join that completes between the handler's check and the take (safety review 0.9 S2);
  - the store trait offers reset-and-stage as one operation (S3);
  - `scenario_wi_fi_join_write_refused` (`config` delta);
  - the candidate password wiped at the end of every outcome (I13);
  - a proptest over the driver with random step results and delays, `Busy` sequences and verdict delays: I4, I7, I8, I11, I17, and every run ends with an outcome within 63 s or a restart request with none (S5);
  - every timeout path.

  Verify: host gate [L1] **Result (2026-12-17): `JoinDriver` command/event machine (`config::wifi::join`) with a model glue; proptest over I4, I7, I8, I11, I17 and the 63 s bound [L1].**

  **Implementer safety self-check (owner rule 2026-12-13), group 2:**
  1. Check then use: OK. I17 is checked in `take_request`, where the password is used; the store's reset and staging are one `JoinStep::Stage`, with no `.await` between them; `Staged` is honoured whatever the time.
  2. Await points: OK. The driver has none; between its steps another task can only `submit`, which the slot and the published flag refuse. `set_config` is fed before any `.await` (no deadline in that phase).
  3. Cancellation and drop: OK. `withdraw` (the handler's drop guard, group 3) frees an untaken request and wipes it; a refused slot is reclaimed by the next `submit`; a taken request always reaches a `finish_*`, which wipes.
  4. Partial failure: OK. Nothing is staged before an association and an address; a failure before staging or after a refused write restores the previous credentials; a staged write with no verdict ends in `RestartUnknown` (no restore, patient restart token), and the record is old or new in full.
  5. Time and ordering: OK. Injected monotonic ms only; a tie at a bound goes to the bound; late or stray events are ignored; the retry gap is the only staging deadline; join numbers start at 1 and are never reused.
  6. Invariants: I4, I7, I8, I10, I11, I13, I16, I17 and the 63 s bound each have a test; the proptest `join_sequences_hold_the_invariants` checks the driver against a separate store model.

## 3. Firmware glue (`firmware/esp32`)

- [x] 3.1 `ap_dhcp.rs`: `ServerOptions::dns = [AP_ADDRESS]`; the DNS loop in the same task (`select` with the DHCP server), on a UDP socket whose buffers are heap boxes made at boot, with TTL 10 s, calling `api::captive::dns_reply`. `net.rs`: the access point's `StackResources<6>` from a heap box made at boot, not a `StaticCell` (as probe 0.2, F32). The DHCP server options are built by a function with an L1 test that they name 192.168.4.1 as router and only DNS server (`scenario_phone_joins_the_access_point`, design R10). Verify: firmware gates, `build.sh test esp32` links, and the core-0 margin before and after recorded in design D8 [L1] **Result (2026-12-17, branch `setup-g3a`): done. `ap_dhcp_options.rs` (the options, `include!`d by `crates/api/tests/ap_dhcp_options.rs`: `scenario_phone_joins_the_access_point`); `DnsState` heap box (sockets 2 x 512 B, query and reply 2 x 512 B) made in `main` before the tasks start; `StackResources<6>` heap box. Gates green; `test esp32` links; margins and sizes in design D8 (group 3 measures). L2 smoke on the esp32s3 test image: the log shows the DNS loop up; the DNS answer itself is not reachable on esp-emu (UDP `hostfwd` reaches the station stack only, F30), so it stays L3 (0.3 done, 7.6).**
- [x] 3.2 `http.rs`, access-point connection tasks only: on a request, call `api::captive::classify` before the guard and write its answer. The station path is unchanged (I1, I6). `with_policy` takes the connection's interface and builds the address list with the 1.3 helper (I19). Verify: firmware gates [L1] **Result: done. `classify` is asked in `Api::call_path_router_service` before any buffer and before the guard; the answer is `assets::Headers::Captive` over `Response::empty` (`CaptiveAnswer::location()` added to `api`, a test keeps it equal to the static bytes), the connection closes after it; `with_policy` is `HostPolicy::for_interface`. L2 smoke (throwaway test, not committed) on the esp32s3 test image through the access point: probe 302 `?portal`, Apple probe, typed address 302 `/`, HEAD, foreign `/api/` 403, POST 403, no Host 403, own-address probe 404 (normal pipeline), foreign `/` 302 (no UI bytes), `/debug/stats` `captive.http` 6; `test_http.py` and `test_assets.py` pass except `test_scenario_info_and_state_answer_on_the_station_address`, which fails on `info.network.join` (group 1.6, not this task; belongs to 4.x). 3.5 count: `captive.http` and `captive.dns` in `/debug/stats` are done here; the join-restart-delay override is the other part of 3.5.**
  **Implementer safety self-check (owner rule 2026-12-13), tasks 3.1 and 3.2:**
  1. Check then use: OK. The allow-list is built by `with_policy` at each use (the station address read in the same call that decides), the interface is a property of the connection task, and the captive decision is made from one `classify` call with no `.await` between the policy and its result; the DNS answer depends on nothing but the query.
  2. Await points: OK. Between `classify` and the write there is one, the drain of the request body (`finalize`, 5 s read bound); another task can change the station address or the stored names there, and the worst effect is a redirect to 192.168.4.1 where the guard would now allow the Host, which carries no data. In the DNS loop the awaits are the receive and the send; the answer is a pure function of the datagram.
  3. Cancellation and drop: OK. The captive path takes no buffer, token or slot before it writes; a dropped future leaves the `Conn` flag, which `reopen()` clears at the next connection. A dropped DNS socket closes and returns its slot to the pool; the heap box is leaked on purpose, owned by the task for the life of the unit.
  4. Partial failure: OK. Nothing is written to flash, NVS or any shared state; a failed send drops that answer, a failed receive or bind restarts the DNS socket after 5 s, and DHCP and DNS stop each other only if the task itself is dropped (it never is). A power cut leaves nothing half-done.
  5. Time and ordering: OK. No timestamp is compared; the TTL is the constant 10 s in `api`; the test-image counters are relaxed atomics that nothing orders against; a repeated or reordered request is a fresh, stateless decision.
  6. Invariants: I1, I2, I3, I5, I6, I19 are tested in `api` (`captive/tests.rs`, proptests). The firmware side keeps them by construction and is checked at L2 in 4.1: the station stack gets no DNS socket (`dns_loop` takes the access point stack only), `classify` gets `self.interface()`, `with_policy` gets the same. Not host-testable: the picoserve head of `Headers::Captive` (checked by the L2 smoke above, byte for byte equal to `CaptiveAnswer::bytes()` but for the empty reason phrase picoserve writes).
- [x] 3.3 The `wifi-join` handler on both interfaces. The join mailbox follows the scan pattern (heap box at boot, depth 1, numbered, `busy` at once on the join flag of 2.1, withdraw on cancellation before it is taken) and carries `via_station` and the candidate credentials as `(ssid, Option<Secret>)` (they stay in the heap slot, design D8 R7; the handler calls `JoinMailbox::submit(via_station, ssid, Option<&[u8]>)`, which copies the password into the slot in place, and holds a drop guard that calls `withdraw(n)`). On a take with `None`, the `wifi` task fills the password from its own current credentials only when their SSID equals the requested one, else refuses the take and the handler answers 422 `invalid_field` `wifi_psk` (I17, safety review 0.9 S2). The slot's password is wiped when its join ends, whatever the outcome (I13, S7). The 202 comes once the `wifi` task has taken the request; the handler waits at most 2 s for the take, then withdraws: withdrawn → 503 `busy`, already taken → 202 (design R5). Verify: firmware gates [L1] **Result (2026-12-17, branch `setup-g3b`): `firmware/esp32/src/join.rs` (hand-off boxed at boot, `handle` with the `Withdraw` guard, `submit` synchronous so the parsed request and its password are dropped before the first `.await`, `status()` for `info.network.join`); `http.rs` dispatches `Call::WifiJoin` with the connection's interface. Gates: fmt, lint (release and test), `test esp32s3` and `test esp32` green; `release esp32` fails its link on the core-0 stack floor until 3.1 lands (below, 3.4). Not ticked for that reason. **Ticked on the merged branch `setup-g3` (3.1 + this, 2026-12-17): every firmware gate green, release esp32 links (3.6). `tests/l2/test_http.py::test_scenario_info_and_state_answer_on_the_station_address` now expects `info.network.join` present and null (no join since boot); it passes at L2 on the esp32s3 test image.**
- [x] 3.4 `wifi.rs`: run the 2.3 driver in the `wifi` task (sole radio owner):
  - the 1 s grace when `via_station`;
  - candidate configuration in the current mode;
  - `connect_async` within `JOIN_CONNECT_TIMEOUT` 30 s (the boot path keeps `ATTEMPT_TIMEOUT` 20 s);
  - address polled on the station stack;
  - store through `installer::stage_system` under the PUT lock;
  - restore on failure; credentials replaced on success;
  - `setup_joined` when the access point is running, else `station_connected`;
  - `restart::request_unattended()` at `restart_due_ms`;
  - `info.network.join` published in atomics, as the station view is;
  - the store of D5 step 5 (R2): `Busy` retried, `SYSTEM_RESULT` reset and the staging in one synchronous block with no `.await` between them (S3), the `SystemUpdate` built inside that block only; no verdict in 10 s → no outcome, `restart::request_unattended()` (3.7);
  - the restart deadline checked in the main loop, so a join running at it delays the request until it ends (I11); the deadline restart is `restart::request_unattended()` too.

  The password is never logged. The `wifi` task pool size before and after, from the link map, recorded in design D8 (R7: driver state held across `.await`s under 256 B). Verify: firmware gates [L1] **Result (2026-12-17, branch `setup-g3b`): `firmware/esp32/src/wifi/join_run.rs` runs `JoinDriver` per its glue contract; the task's credentials are its own (`Credentials::{ssid, psk}`, replaced by `finish_joined`, restored on failure); the PUT lock is held from the first staging attempt (across a manager `Busy` retry) through the verdict wait (`installer_path::{lock_for_join, stage_join}`: reset and staging in one synchronous call, a factory reset refused at once as `not_saved`); a failed join always disconnects (cancels a connect cut at 30 s) and re-applies the previous network, a refused restore re-applied by the policy (`WifiPolicy::radio_unapplied`); `RestartUnknown` publishes nothing, keeps the gate `Joining`, requests the patient restart and parks the task (scans answered `busy`). The timed restart is taken at the top of the main loop, between joins, and dropped once any restart was requested (`restart::requested()`); no join is taken once a restart is requested. `info.network.join` is read from the mailbox in one critical section (one value, I9; not two atomics). Sizes (link map, esp32): `wifi_task` pool 552 → 584 B (+32 B), `restart_task` 152 → 160 B, HTTP pools unchanged; core-0 statics +304 B (`.data` +256 B: switch and pointer tables the linker keeps in DRAM, `.bss` +48 B): release esp32 stack 32,912 → 32,608 B, **below the 32,768 B floor until 3.1 frees its 3,576 B `StaticCell`** (expected margin about +2,400 B after it); test esp32 33,584 → 33,280 B (margin 512 B). Image: release esp32 1,082,288 → 1,095,120 B (gate 1,172,864 B, headroom 77,744 B; measured with the stack floor lowered for the measurement only), test esp32 1,128,384 B, test esp32s3 1,149,776 B (gate 1,572,864 B). Not ticked: the release esp32 link waits for 3.1. **Ticked on `setup-g3` (2026-12-17): release esp32 links with 3,184 B of core-0 margin (3.6). Safety review of group 3, M1: an address is taken only after the task saw the station stack's link down since the disconnect (`JoinDriver::address_cleared`, fed from `!Stack::is_link_up()` at the end of the disconnect, before the candidate's configuration and in every address poll; an empty address alone does not count, group 3 code review); a disconnect that reaches its 2 s bound before that ends `failed` and restores (design failure row S6; tests `a_stale_address_at_the_disconnect_bound_fails_the_join`, `an_address_is_taken_only_after_it_was_seen_cleared`, the model proptest's `stale_address`).**
- [x] 3.5 `/debug/stats` gains the captive answer count (test images only). A `test-hooks` override of the 300 s delay (`POST /debug/join-restart-delay {s}`, 5–300) for 4.4. Verify: firmware gates [L1] **Partial (2026-12-17, branch `setup-g3b`): `POST /debug/join-restart-delay {"s":5..=300}` in `hooks.rs`, applied to the joins that follow through `WifiPolicy::set_setup_restart_ms` (never above 300 s; test `the_setup_restart_delay_override`). The captive count is with 3.1/3.2.** **Ticked on `setup-g3` (2026-12-17): the captive counts (3.2) and the override (above) are both in; firmware gates green.**
- [x] 3.6 Size and memory after groups 1–3, in design D8: release and test esp32 image sizes and headroom; core-0 margin (release, test, emu esp32); heap free at boot on the esp32s3 L2 image with the access point up. Verify: figures recorded [L1, L2] **Result (2026-12-17, `setup-g3` with the group 3 review fixes): design D8 row "Measured, task 3.6". Release esp32 1,100,624 B (headroom 72,240 B under the 1,172,864 B gate; +18,320 B over 05a60fb, above the +12–15 KB estimate), test esp32 1,134,432 B, emu esp32 1,128,128 B, test esp32s3 1,155,776 B. Core-0 margin over the 32 KB floor: release 3,184 B, test 3,840 B, emu 8,656 B. Free heap on the esp32s3 test image, fresh unit, access point up, no client (L2): `all-spawned` 80,064 B, at rest 74,720 B, low-water 72,712 B, each 6,192 B under the same boot of 05a60fb (86,256 / 80,912 / 78,904 B): the socket set, `DnsState` and the join mailbox, as D8 budgets. The classic chip's figure stays L3 (7.6).**
- [x] 3.7 Patient restart (design D6, safety review 0.9 S1): `restart::request_unattended()` waits for the conditions of `restart::request()` (observation, no operation in flight, no user write due, every applied command published, the reset and `otadata` holds), re-checked every 1 s, cut with a warning only after 60 s; `restart::request()` keeps its 2000 ms. The rule is sans-IO in `api::reset` beside `restart_waits_for_user_write`. Tests: a degraded Off store of 5000 ms is waited for (I18); a store still pending at 60 s is cut; the 2000 ms bound of `request()` is unchanged. Verify: host gate and firmware gates [L1] **Result (2026-12-17, branch `setup-g3b`): `api::reset::RestartKind::{Requested, Unattended}` (2000 ms checked every 10 ms; 60 s checked every 1 s), tests `an_unattended_restart_waits_for_a_degraded_off_store`, `an_unattended_restart_cuts_a_store_still_pending_at_60_s`, `a_requested_restart_keeps_its_2000_ms_bound`; `restart::request_unattended(UnattendedRestart)` in the firmware (the kind is read when the restart task wakes: an unattended request made before that makes the whole wait patient). Host gate green; firmware gates as 3.3. Not ticked: the release esp32 link waits for 3.1. **Ticked on `setup-g3` (2026-12-17). Safety review of group 3, L2: the wait and its cut are one sans-IO value, `api::reset::SettleWait` (`check(now, held, settled)` → `Settled`, `GaveUp` or `CheckAgainIn(ms)`; the bound restarts at a hold's end and is kept across the log flush), which `restart.rs` drives; the three tests run that value, and `a_hold_restarts_the_restart_bound` covers the hold.**

  **Implementer safety self-check (owner rule 2026-12-13), tasks 3.3, 3.4, 3.5 (hook), 3.7:**
  1. Check then use: OK. An address is taken only when the driver was told, in this join and after the disconnect, that the station stack saw the link down (which drops the lease in the same runner poll), and the station is connected and has an address at the poll that takes it (no `.await` between the check and `address_found`) (review M1). The join flag is only an early answer; the take re-checks the gate (`admit_join`) and I17 in the same critical section, and is not made once a restart is requested. The staging's factory-reset check, the verdict reset and the staging are one synchronous call under the PUT lock. A restart's conditions are checked again after its log flush with no `.await` before the reset (unchanged).
  2. Await points: grace, disconnect, connect, address poll, lock wait, verdict wait, the failed join's disconnect. Meanwhile another task can submit (refused: slot running, flag `busy`), scan (answered `busy`: gate `Joining`), PUT system (before the lock: its job makes the join's staging `Busy`, retried; after: 503 `busy`), request a restart (cuts the join; the record is old or new in full, F15), or join/leave the access point (not seen: the known blind spot of a connect attempt). The network stack's runner can clear or set the station address at any poll's `.await`; a lease left from the previous network is never taken (M1).
  3. Cancellation and drop: OK. A dropped handler withdraws its untaken request (wiped); a taken one runs to its end. The join future runs inside the task and is never dropped; the PUT lock guard is dropped at the verdict or the join's end; a connect cut at its bound is cancelled by the finish's disconnect. The restart task is never cancelled.
  4. Partial failure: OK. Nothing is stored before association and address; a refused or unsaved store restores the previous network; a lost verdict restores nothing and restarts (the record decides, I8); a power cut at any point leaves the old or the new record (F15); a refused restore is re-applied by the policy with its 5 s retry; a disconnect cut at 2 s with the previous lease still there ends `failed` before anything is staged (M1).
  5. Time and ordering: OK. One clock, `embassy_time` ms, for the driver, the restart and the policy; ties go to the bound (driver); a verdict of an earlier PUT cannot be read as the join's (reset in the staging block; a manager `Busy` stages nothing); late join results are ignored by the driver; `info.network.join` is one value (I9).
  6. Invariants: I4, I7, I8, I10, I11, I13, I16, I17 by the 2.x tests the glue follows; I9 `the_join_status_is_published_under_its_own_number`; I18 the 3.7 tests on `SettleWait`, the value the firmware drives (review L2); I7's stale lease: two driver tests and the model proptest (M1); I11's "between joins" and I8's restore in the glue are L2 (group 4: 4.2–4.4).

## 4. Emulated tests (`tests/l2`, per probe 0.1)

- [ ] 4.1 `test_captive.py`, through the access point and through the station:
  - "Phone probe", "Apple probe", "Address typed in a browser", "API path under a foreign host", "Write under a foreign host", "Foreign host through the station", "Missing Host";
  - "Foreign host on the UI through the access point" and "Rebinding host on the UI" (I1, I2, I3, I6);
  - "No responder on the station side": a DNS query through the station's UDP forward (F30) gets no answer (I6, safety review 0.9 S5);
  - "Access point address through the station": with the access point kept after a good join (4.3), Host 192.168.4.1 through the station forward is 403 (I19).

  Verify: green on `L2_CHIP=esp32s3` [L2]
- [ ] 4.2 Join through the station (the harness on the station `hostfwd`, Nova on esp-emu's `myssid`):
  - "Join accepted through the station": the 202 with its number arrives (I4, F39), then the link drops and comes back;
  - "Join through the station" of `myssid` with the right password: `info.network.join` `joined`, the stored record read back through `GET installer/system`, and with the 3.5 delay override at 10 s no restart within 20 s (I11);
  - "Wrong password through the station": `failed` `wrong_password` (about 21 s on esp-emu, inside the 30 s bound), Nova back on `myssid`, record unchanged (I8).

  Verify: green [L2]
- [ ] 4.3 Join through the access point against esp-emu's `myssid`: "Join accepted", "Join while a scan runs", "No session", "Wrong password" (`wrong_password`, not `failed`: F33), "Network not in range", "Right password" (the stored record read back through `GET installer/system`; `info.network.station` and `join`), "Outcome of a wrong password", "A later join". After "Right password", 192.168.4.1 still answers through the access-point forward ("Access point kept after a setup join", design R10). The console is scanned for the test passwords (I13). After the joins, `/debug/stats` `join.stage_worst_us` (the staging's critical section, design D8) is recorded in D8 and is under 1,000 µs. The DNS scenarios stay L1 and L3 (F30). Verify: green [L2]
- [ ] 4.4 "Nobody finishes the setup" with the 3.5 delay override at 10 s (one restart, the station joined after it, the access point down) and "Restart requested earlier" (no second restart). "Off just before the timed restart" (I18, safety review 0.9 S1): a charge running on the simulator, the 3.5 override at 10 s, `/debug/config-delay` set to 5000 ms (above the 2000 ms of `restart::request()`, so a return to it fails the test), mode Off sent 1 s before the deadline; after the restart the mode is Off, Nova sends no `$FE`, and the first `$SC n V` is at most the target before the restart. `/debug/join-restart-delay` changes only the restarts armed after it is set (a join that already succeeded keeps its 300 s deadline): set it before the join. Verify: green [L2]
- [ ] 4.5 L2 tests that PUT Wi-Fi fields (owner answer Q4):
  - `tests/l2/test_installer.py:272-274` and `tests/l2/api_guard.sh:102` build the PUT body from the GET document: drop `wifi_ssid`, and add a "Wi-Fi fields refused" check (400 `invalid_body`, nothing stored);
  - `tests/l2/test_console_secrets.py:87-88` checks that a Wi-Fi password sent in a PUT never reaches the console: send it in a `wifi-join` instead (I13, with 4.3);
  - the `nova-nvs` images (`--wifi-ssid`, `wifi_psk` in secrets: `test_network.py`, `test_wifi_scan.py`, `nvs_support.py`) write NVS directly and stay.

  Verify: green on `L2_CHIP=esp32s3` [L2]

## 5. First-run UI (`web-ui`)

- [x] 5.1 First portal page (D7): `?portal` detection; before any login, "Open in browser" (user agent `Android` → `intent://<hostname>.local/#Intent;scheme=http;end`, the hostname from `info`, with 192.168.4.1 kept as one constant for the 7.1 fallback (owner Q6); `iPhone`, `iPad` or `Macintosh` → `/success.html` on 192.168.4.1 with the one-line hint naming `http://192.168.4.1`; others → none (owner Q7 revised)), "Continue here", the address with a copy action (`execCommand` fallback, selectable text) and the `.local` name. `web-ui/public/success.html`: Apple's success content, `<HTML><HEAD><TITLE>Success</TITLE></HEAD><BODY>Success</BODY></HTML>`. Tests: `scenario_portal_window_on_android`, `scenario_portal_sheet_on_an_iphone`, `scenario_continue_here`, `scenario_desktop_browser_on_the_portal_marker`, `scenario_mac_captive_window`, `scenario_copy_without_a_secure_context`. Verify: UI checks [L1]
- [x] 5.2 Wi-Fi step and Settings Wi-Fi section use `wifi-join` on both interfaces. "Connecting…" until the own join number ends. Messages per reason, with the password field cleared after sending (`web-ui` "Credentials do not linger"). The password member rule of D7 (R3: absent only for the stored SSID with an empty field, `""` for an open network). On 503 `busy`: "Nova is busy, waiting…", the same request every 3 s for at most 30 s, then "Try again" (R4). `n_prev` noted before sending; the lost-202 rule of D7 (R6). Through the station: the warning with `.local` before sending; reconnection and outcome; the lost-202 rule (I14); the 60 s hint without a failure. The Wi-Fi section drops its "applies at the next restart" notice and its `m1-web-ui` 10.8 "Restart now" (the system form keeps its own). Tests: `scenario_wrong_wi_fi_password_during_setup`, `scenario_network_changed_through_the_station`, `scenario_join_reply_lost_through_the_station`, `scenario_join_reply_lost_and_nova_restarted` (same SSID: "not confirmed", never "applied"), `scenario_join_while_nova_is_busy`, `scenario_nova_gone_after_a_join_on_the_access_point` (S13), `scenario_nova_not_back_after_a_change_through_the_station`, a test that a `joined` under another join number is ignored (I9), `scenario_stored_network_joined_again_without_a_new_password` (no `wifi_psk` member) and `scenario_open_network_chosen` (`wifi_psk` `""`). Verify: UI checks [L1]
- [x] 5.3 Resume on the access point after a join: the end page without login, with the PIN asked only for the restart. Tests: `scenario_fresh_unit` (end page before any restart), `scenario_browser_opened_after_the_join`, `scenario_reload_mid_setup` unchanged. Verify: UI checks [L1]
- [x] 5.4 End page and follow:
  - station address first, `.local` second, both shown from the `joined` outcome;
  - "Open Nova on my network": a confirmation that repeats the address and `.local`, then the restart;
  - in the portal window, "Open in browser" again (same rule as 5.1);
  - the no-cors check every 2 s, navigation only after an answer;
  - the 60 s hint, with checking continuing.

  Tests: `scenario_address_noted_before_the_restart`, `scenario_back_on_the_home_network` and `scenario_phone_does_not_return_to_the_home_network` with a fake fetch (I12). A Playwright test serves the page from one origin and the "new address" from a second one that starts answering after a delay; the page navigates only then. Verify: UI checks [L1]
- [x] 5.5 FR and EN strings for every new text; the accessibility checks of `m1-web-ui` hold (focus order, contrast). Verify: UI checks [L1]
- [x] 5.6 Bundle rebuilt into `firmware/esp32/ui/`, UI gzip figures recorded in design D8, the 92,160 B budget held. Verify: UI checks, then `build.sh release esp32` green [L1]
- [x] 5.7 No Wi-Fi field in the system PUT (owner answer Q4): `web-ui/src/lib/system.svelte.ts:145-148` sends neither `wifi_ssid` nor `wifi_psk` (the system form, `InstallerSystem.svelte`); `WifiEditor.svelte` (l.42-106) moves from `system.edit('wifi_ssid')` and the PUT to its own join state (5.2); the setup resume rule (`App.svelte:64,81`) keeps reading `wifi_ssid` from GET. Tests to rewrite: `web-ui/test/wifi.test.ts` (l.118-212), `web-ui/test/setup.test.ts:120-121`, `web-ui/test/api.test.ts:195` (credential test through the join), `web-ui/test/installer-resources.test.ts:245-274`, `web-ui/e2e/setup.spec.ts:76-84`, `web-ui/e2e/wifi.spec.ts`; the fixtures (`test/fake/fixtures.ts:30`) keep the GET shape. New: `scenario_system_form_carries_no_wi_fi_field`. Docs: `ui/mockups/README.md:136` names the join. The PUT Wi-Fi notes in `m1-api-v1` design (l.66, 92) and `m1-web-ui` design (F46, l.238) stay as history: this change's deltas MODIFY the requirements. Verify: UI checks [L1]

## 6. Reviews and wrap-up

- [ ] 6.1 Code reviews of groups 1–5 as routed above; findings fixed. Verify: each review PASS recorded in this file [review]
- [ ] 6.2 Safety-reviewer on the diff: the captive path in `http.rs` and `api::captive`, the join sequence (both interfaces, grace, restore), the restart deadline, the route's access rules. Verify: PASS [review]
- [ ] 6.3 `tests/l2/README.md` and `firmware/esp32/README.md` describe the captive portal, the join on both interfaces and the debug overrides. Verify: docs updated [review]

## 7. Hardware validation (owner, L3)

- [ ] 7.1 Fresh unit (factory reset), Android phone, mobile data on:
  - the portal window opens by itself;
  - "Open in browser" (owner Q6: `intent://<hostname>.local/…`): the window closes and the browser opens on `http://<hostname>.local/`, served by Nova over the access point;
  - the setup in the browser; the join succeeds on the home network;
  - the end page shows the address and `.local` before the restart; "Open Nova on my network" lands on the station address with nothing typed, or the noted address works.

  Record the times, whether any step needed typing, and whether Android showed a "sign in to network" notice again during the setup (F40). For Q6 (design R12, decided): whether the browser opens on the `.local` name over the access point, and whether a reload after the restart, with the phone back on the home network, reaches Nova. If the `.local` escape fails, record it and switch the 5.1 constant back to 192.168.4.1 (verified, F35). Verify: owner report [L3]
- [ ] 7.2 Same as 7.1 with "Continue here" in the portal window: whether the window stays open through the join (F40); the end page shows the address with a working copy action; the unit is reachable at that address after the restart. Verify: owner report [L3]
- [ ] 7.3 Wrong password, then the right one, in the Wi-Fi step: the refusal is shown on the access point, nothing is stored (the unit comes back on the access point after a restart), and the second try succeeds. Verify: owner report [L3]
- [x] 7.4 iPhone (if available): 7.1 with Safari. Verify: owner report [L3] **Moved to `v1-real-charger-validation` 5.2 (owner 2026-12-17: no iPhone on the bench), with F28 and the `/success.html` escape (F36).**
- [ ] 7.5 Configured unit with its network switched off: the fallback access point after 60 s opens the portal window; a join, from the browser, to another network on another channel than the access point succeeds and the unit lands there. Record the phone's gap while the access point moves channel and whether the page's stream reconnects by itself (F10, F40). Verify: owner report [L3]
- [ ] 7.6 Free heap and the `/debug/stats` captive answer count with a phone idle on the access point for 10 min, before and after the `intent:` escape (which marks the network connected, F35, so background apps may send more traffic to Nova: design R8); the unit stays responsive through the station afterwards. Verify: owner report with figures [L3]
- [ ] 7.7 Wi-Fi change through the station, from the Settings Wi-Fi section in Chrome on the home network:
  - (a) the same network with its password typed again: the page shows "joined" without being reloaded, and whether the page's WebSocket and an HTTP keep-alive connection recovered by themselves (F40);
  - (b) a wrong password: the refusal is shown, the unit is back on the home network, nothing stored;
  - (c) if a second network is available (guest network, second router): the page says it lost Nova, and Nova answers at `http://<hostname>.local` on that network; then back to the home network the same way.

  Record whether the 202 arrived each time (F39) and the times. Verify: owner report [L3]
- [x] 7.8 Hidden network (owner 2026-12-17: the manual SSID field stays for hidden networks; the join connects at once and stores nothing when it fails): a router or phone hotspot with its SSID hidden, joined from the Wi-Fi section by the manual SSID field, on the access point and through the station: the unit joins and keeps it after a restart; the same with a wrong password or a mistyped SSID: `wrong_password` or `not_found`, nothing stored, the previous network back. Verify: owner report [L3] **Dropped (owner 2026-12-17): already tested by the owner, works.**
