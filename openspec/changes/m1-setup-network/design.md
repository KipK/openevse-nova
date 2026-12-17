# Design

## Context

See proposal.md (Why). Today:
- **Access point.** It is up with no stored SSID, or after 60 s without a station, always beside a station interface (`m1-web-ui` D10, F-I7). It sits on 192.168.4.1/24 with its own embassy-net stack, 3 HTTP connection tasks and an `edge-dhcp` server that announces the access point as router and no DNS server.
- **Host guard.** Every route, UI assets included, refuses a Host that is not allowed with 403, on both interfaces (`m1-api-v1` D9).
- **First run.** The last step stores the network with `PUT installer/system`, then asks for a restart and shows `http://<hostname>.local` (`m1-web-ui` D7).
- **Settings Wi-Fi section.** It stores the network with `PUT installer/system` and says "applies at the next restart", with a "Restart now" button beside the notice (`m1-web-ui` 10.8, interim).

Crates touched:
- `crates/api`: captive decisions, the DNS reply wrapper, routes and DTOs (`no_std`, host-tested);
- `crates/config::wifi`: join gate and policy (`no_std`, host-tested);
- `firmware/esp32`: glue only;
- `web-ui`.

### Changed by task 0.7 (2026-12-17, probes 0.1–0.6 and owner decisions)
- **A Wi-Fi change through the station applies without a restart** (owner decision). The join route serves both interfaces; through the station it waits 1 s before it cuts its own link, so the reply gets out (D5, D7).
- **No portal release** (D4). Probe 0.3: Android sends no new probe after `portal-done` and its window does not close (F21). The route, the release table and the "internet OK" probe answers are removed.
- **"Open in browser" on the first portal page** (owner direction from 0.3): Android's `intent:` link, which closes the window and opens the browser (F35); on Apple devices a page with Apple's success body (F36, unverified on Nova). The address, copy action and `.local` stay as fallbacks everywhere (D7).
- **The connect bound of a join is 30 s**, not 20 s (F33: esp-emu 20.9 s; a real router 6.7–7.1 s).
- **The join is the only way to set the station network** (owner answer Q4, 2026-12-17): `PUT installer/system` no longer accepts `wifi_ssid` or `wifi_psk` (D5).
- **The UI picks the escape link from the user agent** (owner answer Q5, 2026-12-17; D7).
- **The end page shows the station address and `.local` before the restart; the follow is a bonus** (probe 0.6: Chrome reloaded the page and lost it when the phone changed network by itself, F38).

## Goals / Non-Goals

Goals:
- the phone opens the setup page by itself, and one tap moves the setup to the real browser;
- a wrong Wi-Fi password is reported while the phone can still reach Nova, on the access point and through the station;
- a Wi-Fi change applies without a restart, and a failed one leaves the previous network stored and joined;
- the user sees Nova's station address and `.local` name before the access point goes away; the browser follows by itself when it can.

Non-goals (beyond the proposal's Out of scope):
- server-side user-agent sniffing (the UI picks the escape link from the user agent, owner answer Q5: D7);
- a hostname-based redirect (`.local` is shown, never relied on);
- any change to the access-point password, client cap or lease rules;
- making the portal work for a client that uses its own DNS (VPN, strict private DNS, DoH with no fallback). Such a client types `192.168.4.1`, as today;
- making a phone's captive portal state "validated" (no probe success answers, D4);
- storing a network that cannot be joined now, or forgetting the stored network other than by a factory reset (owner answer Q4: the join is the only way to set the station network, D5).

## Facts and assumptions

Every decision below rests on these rows. A row still unverified names the later task that checks it, and the design holds for either answer.

| # | Claim | Evidence | Status |
|---|---|---|---|
| F1 | `edge-dhcp` 0.8.1 `ServerOptions` has public `dns: &[Ipv4Addr]` (option 6) and `captive_url: Option<&str>` (option 114) | `~/.cargo/registry/…/edge-dhcp-0.8.1/src/server.rs:24-31,150-165` | verified (source) |
| F2 | `edge-dhcp`'s `Lease { mac, expires }` fields are private. `io::server::run` loops internally, with no hook per acknowledgement | `server.rs:7-19,52`; `io/server.rs:56-80` | verified (source). No longer load-bearing (no release table, D4) |
| F3 | `edge-dhcp` keeps a lease per hardware address until it expires, hands out never-leased addresses first, and frees one at once on Release or Decline | `server.rs:204-265` | verified (source) |
| F4 | Nova's access-point DHCP announces the access point as router and no DNS server (600 s leases, `.2`–`.5`) | `firmware/esp32/src/ap_dhcp.rs:9-11,32-52` | verified (code) |
| F5 | The access point's stack has a static 192.168.4.1/24, no gateway and no DNS servers. Its `StackResources<5>` is a `StaticCell` in `.bss` (its DNS socket, DHCP and 3 HTTP) | `firmware/esp32/src/net.rs:38-48,153-165` | verified (code) |
| F6 | An HTTP connection task knows its interface by its slot: `ap_task` serves slot `STA_HTTP_TASKS + id` | `firmware/esp32/src/http.rs:366-373` | verified (code) |
| F7 | `check_host_origin` answers 403 `origin_rejected` for a missing or non-allowed Host on every route. 192.168.4.1 is an allowed name only while `wifi::ap_running()` | `crates/api/src/guard.rs:36-80`; `firmware/esp32/src/http.rs:694-700` | verified (code) |
| F8 | The UI asset lookup ignores the query string, and `/` is `/index.html` | `crates/api/src/ui.rs:28` | verified (code) |
| F9 | esp-radio `set_config` stops and restarts Wi-Fi only when the mode changes. With the same mode, the access-point configuration is re-applied only if it changed | `esp-radio-1.0.0-rc.0/src/wifi/mod.rs:3421-3530,4066-4075` | verified (source); L2 probe 0.1: same-mode `set_config` returned `Ok` at +0 ms and the access-point client stayed (F34); L3 probe 0.5: same on the 4 MB board |
| F10 | esp-radio's access-point config sets `csa_count: 3`; ESP-IDF announces a channel switch when the station moves the access point to its channel. Phone behaviour on a move | `mod.rs:4049`; probe 0.5 (b) | field verified (source). **L3 0.5 (Pixel 9, Android 17):** access point moved 6 → 1 by a debug route and back 1 → 6 by a failed join's restore: the phone stayed associated each time, the page saw about 4 s without answers (10–13 s in an earlier run) on the first move and no gap on the second. A join that moves the access point on purpose was not run → 7.5; the UI reconnects either way (D7) |
| F11 | `connect_async` returns `Failed(DisconnectedInfo { reason })`. Reasons seen on a failed join | `mod.rs:649-800,3820-3866`; probes 0.1, 0.5 | **verified.** esp-emu (L2 0.1): absent SSID → `NoAccessPointFound` after 2.1 s; wrong password → `HandshakeTimeout` after 20.5–21.0 s. Real router (L3 0.5, home router on channel 6): wrong password → `FourWayHandshakeTimeout` after 6.7 s and 7.1 s; absent SSID → `NoAccessPointFound` after 2.1 s |
| F12 | The `wifi` task is the sole radio owner and loads its credentials once at start. With the access point wanted, `station_connected` switches to station only (a Wi-Fi restart that drops the association). `station_failed` on a link that was up starts a new outage: retry at once, access point 60 s later | `firmware/esp32/src/wifi.rs:195-240`; `crates/config/src/wifi.rs:144-174,193-195` | verified (code) |
| F13 | Scan hand-off pattern: a depth-1 numbered mailbox boxed on the heap at boot. The handler answers `busy` at once and never waits on the radio owner | `firmware/esp32/src/scan.rs:1-30` | verified (code) |
| F14 | The system write path is `installer::stage_system(SystemUpdate { system, keep_psk, … })` under the installer PUT lock (`try_lock`, 503 when held). The verdict is the next system completion | `crates/api/src/installer.rs:408-430`; `firmware/esp32/src/installer_path.rs:20-23` | verified (code) |
| F15 | A record is applied after a restart as its last completed write, whatever the power cuts | `m1-config` spec "Restarts never raise settings", scenario "Random power cuts" | verified (spec, L1 power-cut tests) |
| F16 | `restart::request()` restarts through the restart service. It waits up to 2000 ms for pending configuration writes and the Off persistence, and holds during a factory reset and the `otadata` mark | `firmware/esp32/src/restart.rs:1-50,80` | verified (code). Safety review 0.9 S1: the 2000 ms cut is shorter than the 5000 ms bound of a degraded Off store (`m1-config` design D6, l.103; `RESTART_WAIT_MS` `firmware/esp32/src/restart.rs:72`), so the restarts this change makes without a user use a patient mode (D6) |
| F17 | Core-0 stack margin over the 32 KB floor is the binding static budget. Rule: new shared state is boxed on the heap at boot | `m1-web-ui` tasks.md 3.8 note, design l.590; probe 0.2 base on 8ff8635: release esp32 96 B, test esp32 768 B (F32) | verified (link map) |
| F18 | Release esp32 image 1,077,184 B on 8ff8635 (gate 1,172,864 B, headroom 95,680 B). UI 71,885 B embedded of 92,160 B | probe 0.2 base build (F32); `m1-web-ui` task 9.2 | verified (L1) |
| F19 | Classic chip, access point only, 1 stream and scans: free heap 97,420 B. End-of-M1 bar ≥ 80 KB steady | `m1-web-ui` design "Measured, task 10.5"; `m1-firmware-integration` D14 | verified (L3, owner) |
| F20 | Probe URLs. Android and Chrome: `/generate_204`. Apple: `captive.apple.com/hotspot-detect.html`. Windows: `www.msftconnecttest.com/connecttest.txt`, `/ncsi.txt`. Firefox: `firefox-portal-detection.com/generate_204` | [SANS ISC 2026-07-21](https://isc.sans.edu/diary/33172); [Firefox docs](https://source.firefox.dev/docs/networking/captive_portals.html) | verified (docs). L3 0.3: Android 17 probes `connectivitycheck.gstatic.com/generate_204`, the 302 to `/?portal` opens the portal window |
| F21 | Android closes its portal window by itself once the network validates | secondary sources (Fortinet tech tip, AOSP mirror) | **refuted on Android 17 (L3 0.3):** after `portal-done` set the release, Android sent no new HTTP probe in the 2 min watched and the window stayed open (it may have closed once, on the very first try, never since) |
| F22 | A phone left on an access point that answers its probes with a redirect stays associated, with no "no internet" switch | L3 0.3 | **verified (Android 17, mobile data on and off):** no notice, no switch, associated through 5 min idle. Apple → `v1-real-charger-validation` 5.2 |
| F23 | With mobile data on, Chrome reaches 192.168.4.1 on the access point | L3 0.3 | **verified (Android 17):** Chrome opened `http://192.168.4.1`. Android had sent no probe since the release, so its network state was the unreleased one: the release played no part (D4) |
| F24 | Android Custom Tabs login needs the RFC 8908 API (DHCP option 114, valid HTTPS certificate) and falls back to the legacy WebView otherwise | [source.android.com](https://source.android.com/docs/core/connect/android-custom-tabs-captive-portal) | verified (doc) |
| F25 | Chrome Local Network Access does not gate local → local requests or top-level navigation | [Chrome blog](https://developer.chrome.com/blog/local-network-access); [LNA guide](https://developer.chrome.com/docs/modern-web-guidance/guides/security/local-network-access) | verified (doc); **L3 0.6 (Android 17 Chrome): no prompt in either run**. Safari → 5.2; the shown address works either way |
| F26 | `navigator.clipboard` exists only in secure contexts; `http://192.168.4.1` is not one. The `execCommand('copy')` fallback | [MDN Clipboard API](https://developer.mozilla.org/en-US/docs/Web/API/Clipboard_API) | verified (doc); **L3 0.3: the fallback copies in the portal window and in Chrome (Android 17)**. Safari → 5.2; the address stays selectable either way |
| F27 | `http://<hostname>.local` resolves on the phone | L3 0.3, 0.6 | **verified (Android 17 Chrome):** on the home network through mDNS (0.6), and on the access point through Nova's wildcard DNS, a unicast A query answered 192.168.4.1 (0.3). Other phones: `.local` is never the only way shown |
| F48 | Apple's resolver sends names under `.local` to multicast DNS only, never to the unicast DNS server, so on the access point (no mDNS responder there) `http://<hostname>.local` would not resolve on an iPhone or iPad | RFC 6762 §3 ("any DNS query for a name ending with `.local.` MUST be sent to the mDNS IPv4 link-local multicast address"), [rfc-editor.org/rfc/rfc6762#section-3](https://www.rfc-editor.org/rfc/rfc6762#section-3); Apple wrote that RFC | **unverified on iOS → `v1-real-charger-validation` 5.2.** The Apple escape therefore stays on 192.168.4.1 (D7); `.local` is shown as text, never the Apple target |
| F49 | macOS opens a captive portal in its own Captive Network Assistant window (a WebKit sheet), not in the default browser; Windows opens the default browser on the redirect. The `/success.html` escape of F36 is reported to end the macOS window the same way as on iOS | platform behaviour; the Mac report came to the owner second-hand (2026-12-17), not read in a source here | **unverified** (no Mac or Windows run) → `v1-real-charger-validation` 5.3. If the window closes without opening a browser, the Mac stays on the access point and the hint under the button names `http://192.168.4.1` (D7) |
| F28 | iOS's portal sheet cannot open Safari from a plain link, and shows "Done" once its probe succeeds | none read | **unverified → `v1-real-charger-validation` 5.2.** The design no longer depends on it: no probe success (D4); the escape is F36; "Continue here", the address, copy and `.local` work in the sheet whatever the answer |
| F29 | `edge-captive` 0.8.1 `reply(request, ip, ttl, buf)`: A/IN gets the address, another type NOERROR with no answer, another opcode NOTIMP, a parse failure `Err` | [docs.rs source](https://docs.rs/edge-captive/0.8.1/src/edge_captive/lib.rs.html); [crates.io deps](https://crates.io/api/v1/crates/edge-captive/0.8.1/dependencies) | API verified (source). **Probe 0.2:** +1,968 B of release image (the `domain` parser is already linked by `edge-mdns`), under the 6 KB bar of D2; no panic over 10^6 proptest cases of the `dns_reply` wrapper, every answer ≤ 512 B, every A record 192.168.4.1 (L1). **L3 0.3:** the phone's queries are answered: 2–18 DNS answers per minute idle (busiest 34), the `.local` A query answered |
| F30 | The L2 harness reaches the firmware over its access point through esp-emu TCP `hostfwd`; UDP `hostfwd` reaches only the station stack | `tests/l2/README.md:100`; esp-emu 1.5.0 start-up warning | **verified (L2 0.1).** DNS over the air stays L1 (proptest) and L3 (0.3, 7.6) |
| F31 | The `info` document goes out on each stream at most once per 5000 ms, rendered into the 2,128 B frame buffer (worst case measured 844 B) | `crates/api/src/ws.rs:77,429-490`; `m1-web-ui` D9 A11 | verified (code) |
| F32 | Sizes on the 32-bit target (probe 0.2, throwaway branch `probe-0-2`, tree 233ffc6 on 8ff8635, link map and `size_of` assertions) | `xtensa-esp32-elf-nm -S` on both ELF files | **verified (L1):** one `SocketStorage` slot 352 B (fixed part 1,808 B); the access point's `StackResources<6>` heap box 3,920 B, replacing the 3,576 B `StaticCell`; `ap_dhcp_task::POOL` 1,424 → 1,688 B; core-0 margin release esp32 96 → 2,816 B, test esp32 768 → 2,368 B; release image 1,077,184 → 1,089,984 B (+12,800 B, of which 3,572 B is the probe page and about 9.2 KB the captive code, the release table and `portal-done` included), test image 1,109,824 → 1,126,576 B. The heap on the classic chip is L3 (3.6, 7.6) |
| F33 | On esp-emu a wrong password returns `HandshakeTimeout` only 20.5–21.0 s after the call, after `ATTEMPT_TIMEOUT` (20 s), so a 20 s bound reports `failed`, never `wrong_password`. A real router answers in 6.7–7.1 s (F11) | L2 0.1 logs below; L3 0.5 | **verified (L2, L3).** D5 step 3 is bounded at 30 s |
| F34 | A live join in `AccessPointStation` mode keeps an associated access-point client | L2 0.1 logs below; L3 0.5 | **verified (L2 esp-emu, L3 Android 17):** the client stayed associated in every case (good join, wrong password, absent SSID, restore) |
| F35 | In Android's portal window, a plain link and a `target="_blank"` link load inside the window. A link `intent://<host>/<path>#Intent;scheme=http;end` (with or without `package=com.android.chrome`) shows Android's "the network requires opening an app, continue in the browser" page; continuing shows a brief "page unavailable" view, closes the window, marks the network connected and opens the browser on `http://<host>/<path>` | L3 0.3 link tests (Pixel 9, Android 17, Chrome; targets 192.168.4.1 and the station address) | **verified (L3, Android 17).** Other Android versions and browsers → 7.1 and `v1-real-charger-validation` 5.2; the address and copy stay on the page either way |
| F36 | On iOS, navigating the portal sheet to a page whose content is Apple's success page ends the sheet and continues in Safari | owner: written for and checked with the upstream gui on an iPhone (upstream page `/success.html` in its welcome step); upstream answers every unknown path in access-point mode with a redirect (`openevse_esp32_firmware/src/web_server.cpp:2163-2194`, read, not copied), so the trick does not need a successful probe | **unverified on Nova → `v1-real-charger-validation` 5.2.** If it fails, the sheet keeps "Continue here", the address, copy and `.local` |
| F37 | Timing of a live join on a real router, and of the restore after a failure | L3 0.5 (4 MB board, home router on channel 6, `/debug/probe` step times) | **verified (L3):** a join requested through the station of the network it was on: disconnected in 5 ms, address gone at 251 ms, associated 59 ms later, address 251 ms later, 574 ms in all; same address; the requester reached the unit again about 1 s after the request. Restore after a failure: associated 0.7 s after a wrong-password verdict, 0.1 s after a not-found one |
| F38 | The follow after the setup restart | L3 0.6 (Android 17 Chrome, page opened at `http://192.168.4.1`) | **verified (L3):** the station address after the restart equals the one shown before (`192.168.1.96`); the unit answered about 5 s after the restart. When the page survived the network change it navigated almost at once; when the phone left the access point by itself during the restart, Chrome reloaded the page from 192.168.4.1, which failed: the follow was lost |
| F39 | On a join requested through the station, the 202 reaches the requester when the `wifi` task waits 1 s after taking the request before it disconnects | none | **unverified → 4.2 [L2], 7.7 [L3].** If the reply is lost, the UI decides from `info.network.station` (D7, I14) |
| F40 | Whether an Android portal window survives a join that moves the access point's channel, whether a WebSocket and a keep-alive connection survive a join, and whether Android shows a new "sign in" notice after the `intent:` escape | not measured in 0.5 (the probe page polls over HTTP only) | **unverified → 7.1, 7.2, 7.5, 7.7.** The UI reconnects after any link loss and reads the outcome from `info` (D7); a notice is cosmetic |
| F41 | `InstallerSystemUpdate` is `deny_unknown_fields`, and the API refuses a body with an unknown field with 400 `invalid_body` | `crates/api/src/dto.rs:152-166`; `crates/api/src/error.rs:106,149`; `m1-api-v1` local-api spec l.58 | verified (code, spec) |
| F42 | `installer::stage_system` merges the update with the stored record when it is staged (kept password, kept extra host names), inside the config owner, under the PUT lock | `crates/api/src/installer.rs:412-429`; F14 | verified (code) |
| F47 | The `wifi` task runs on core 0, the same executor as the HTTP tasks and the `config` task | `firmware/esp32/src/wifi.rs:33-34` (module doc) | verified (code). A synchronous block there is not interleaved with any completion delivery (S3 of 0.9) |
| F43 | The manager refuses a second system job while one is staged or in flight (`StageError::Busy`). A system PUT handler that is dropped releases the PUT lock while its job still runs. The config task delivers each completion to `SYSTEM_RESULT` with no `.await` between the write and the delivery, on core 0 | `crates/config/src/manager.rs:744-755`; `firmware/esp32/src/installer_path.rs:33-36,133-139`; `firmware/esp32/src/config_task.rs:14-18,139-141` | verified (code). Review 0.8 R2: the join must retry `Busy` within its lock window and reset `SYSTEM_RESULT` right before each staging attempt |
| F44 | The scan gate's published "idle" includes the 3 s spacing after every scan and the 10 s cool-down after a timed-out or instant scan, during which the driver may still be scanning; `connect_hold_until_ms` is what holds a station attempt in the cool-down | `crates/config/src/wifi/scan.rs:33-36,123-125,186-189`; `m1-web-ui` D10 | verified (code). Review 0.8 R4 |
| F45 | smoltcp 0.13.1 drops an IPv4 packet whose destination is not an address of the interface, unless AnyIP is on and a route names an interface address as gateway. embassy-net 0.9.1 keeps its `Interface` `pub(crate)`, exposes no AnyIP setter, and its `StaticConfigV4` holds one address. Nova's two stacks do no forwarding between each other | `smoltcp-0.13.1/src/iface/interface/ipv4.rs:185-210`, `iface/interface/mod.rs:413-423,885-894`; `embassy-net-0.9.1/src/lib.rs:111-118,284` | verified (source). Answers the owner's question in Review 0.8 R12 |
| F46 | `m1-config` spec "Installer, system and credential changes are stored before they apply" says that system settings apply at the next restart and take effect only after their write | `openspec/changes/m1-config/specs/config/spec.md` (requirement text) | verified (spec). The join applies the network before it is written (D5): Review 0.8 R1 adds a `config` delta |

### Probe 0.1 log excerpts (L2, esp-emu 1.5.0, esp32s3 `test` image on a throwaway branch, 2026-12-17)
Setup: fresh unit (blank `nvs`: access point up, idle station), `--net user,net=10.0.2.0/24,hostfwd=tcp:…-:80,hostfwd=udp:…-:53`, `--wifi-fw-ap-password openevse`. Probe hooks: a UDP echo on port 53 of each stack and `POST /debug/probe-join?mode=good|wrong|absent` running D5 steps 1 to 3 with fixed credentials. Times are firmware ms.

UDP to the access point (F30). esp-emu at start-up, then the harness sent a DNS query to the UDP forward: no reply and no log line on the access-point socket, with TCP through the access point answering at the same time. After a good join the same datagram reached the station's socket, not the access point's:
```
[WARN  host::net_user] user-net: UDP hostfwd reaches the firmware only through its station link
  568 probe-udp53[ap]: bind Ok(())      (before join: no datagram ever logged on [ap])
104156 probe-udp53[sta]: 29 bytes from 10.0.2.1:40004     (after the good join)
```
Wrong password and absent SSID (F11, F33), join beside the client (F34):
```
  9529 probe-join: mode 1 start, ap_clients 1, connected false
  9529 probe-join: set_config -> Ok(()) at +0 ms
[WARN  peers::wifi_softap] WiFi SoftAP: M2 MIC verification failed     (x2)
 30492 probe-join: connect_async Failed reason HandshakeTimeout at +20963 ms
174034 probe-join: mode 2 start, ap_clients 1, connected false
176137 probe-join: connect_async Failed reason NoAccessPointFound at +2103 ms
203078 probe-join: mode 0 start, ap_clients 1, connected false
203541 probe-join: connect_async OK channel 1 at +463 ms
229085 probe-join: mode 1 start, ap_clients 1, connected true      (a later join from a connected station)
229086 probe-join: step 1 disconnect -> true at +1 ms
249548 probe-join: connect_async Failed reason HandshakeTimeout at +20463 ms
```
Boot path with a stored wrong password and no client (`nova-nvs --wifi-ssid myssid`, psk wrong; 150 s run): every attempt ends at exactly +20000 ms with `wifi: station connect timed out` (107→20107, 21107→41107, …), never with a reason.

Not answered on esp-emu, so left to L3: whether a phone's association survives the channel move (0.5), the `DisconnectReason` a real router gives and how long it takes (0.5), UDP 53 answers over the air (0.2, 0.3). All three were answered on the bench in 0.3 and 0.5 (F10, F11, F29).

## Decisions

### D1. Wildcard DNS on the access point only
While the access point is up, its stack answers every A/IN query with 192.168.4.1 (TTL 10 s). Any other type gets NOERROR with no answer, and a malformed datagram gets no answer. Nothing listens on port 53 of the station stack. DHCP announces 192.168.4.1 as router and DNS (`ServerOptions::dns`, F1).
- **Placement.** The loop runs inside the existing `ap_dhcp` task (a `select` of the DHCP server and the DNS loop): no new task pool (F17). Its UDP socket and its 512 B receive and send buffers are heap boxes made at boot (F32).
- **Options:**
  - (a) **Wildcard, chosen.** Every vendor's probe host resolves (Samsung, Xiaomi and Huawei use their own hosts), a typed address lands on Nova, and `<hostname>.local` works on the access point (F27).
  - (b) Only a list of probe host names. Rejected: the list goes stale and misses vendor hosts, for no gain, since a foreign Host gets no data anyway (D3).
  - (c) No DNS, DHCP option 114 only. Rejected for v1: RFC 8908 needs an HTTPS API with a valid certificate (F24). Not blocked: option 114 is one more `ServerOptions` field once M6 brings TLS.
- **Cost.** Every app on a phone that joins resolves to 192.168.4.1: background HTTPS hits port 443 and is reset (0.3: 152 attempts in 6 min), and background plain HTTP reaches the 3 access-point connection tasks, which D3 closes at once. Measured idle load: 0–4 HTTP and 2–18 DNS answers per minute (F29).

### D2. DNS reply code: `edge-captive`, wrapped in `api`
`api::captive::dns_reply(query, out) -> Option<usize>` calls `edge_captive::reply` (F29) with the `io` feature off. It returns `None` on any error, and it drops a query over 512 B or one whose answer would exceed 512 B.
- **Dependency line:** `no_std` and no alloc; MIT or Apache-2.0; maintained in the `edge-net` family that `edge-dhcp` and `edge-mdns` already come from; reuses the `domain` 0.12.3 parser already linked; +1,968 B measured (F29).
- **Why in `api`:** the wrapper is host-tested with proptest on arbitrary bytes (I5). A crate of its own was rejected: one function, one consumer.
- **Fallback** (not needed after probe 0.2): a hand-written reply in the same function.

### D3. Captive answers on the access-point HTTP path
- **Scope.** A request through an access-point connection task (F6) gets a captive answer instead of the guard's 403 when all of these hold:
  - the method is GET or HEAD;
  - a Host is present, within the guard's bounds, and not allowed;
  - the path does not start with `/api/` or `/debug/`.
- **Everything else is unchanged:** API and debug paths, other methods, a missing Host, and the whole station side.
- **Order:** before `api::route`. The decision is a pure function `api::captive::classify(interface, policy, method, host, path) -> Option<CaptiveAnswer>` (`policy` is the interface's `HostPolicy`, built by `HostPolicy::for_interface`), which returns `None` for the station interface.
- **Answers.** A 302 with an empty body, `Cache-Control: no-store` and `Connection: close`, written from static bytes: no heap buffer, no Nova data.
  - A probe path (`/generate_204`, `/gen_204`, `/hotspot-detect.html`, `/library/test/success.html`, `/connecttest.txt`, `/ncsi.txt`) → `http://192.168.4.1/?portal`.
  - Any other path → `http://192.168.4.1/`.
- **Why the `?portal` marker:** the OS opens its portal window on the probe URL (F20, F35), so the marker tells the UI it runs in the portal window, with no server-side user-agent test. A browser where the user typed an address gets no marker. It is a hint, not a security property: a wrong guess costs one extra choice on the first page (D7).
- **The device address in the allow-list is the one of the interface the request came through** (safety review 0.9 S4; F6 gives the interface): 192.168.4.1 on the access point, the station address on the station. The names (hostname, `.local`, extra names) stay the same on both. Before, both addresses were allowed on both interfaces while the access point was up; with the access point kept beside a connected station (D6) and a home LAN on 192.168.4.0/24, the LAN host 192.168.4.1 would then be a valid Host and Origin on the station side. Nothing legitimate needs the other address: the station address cannot be reached through the access point (F45), and a station client never reaches 192.168.4.1 on Nova. `local-api` "Allowed host names" is MODIFIED accordingly.
- **Why the guarantee of `m1-api-v1` D9 holds.** A rebinding page under a foreign name, pointed at 192.168.4.1 by our own DNS, gets only a body-free redirect to another origin. Reading the redirect target is a cross-origin read, blocked by CORS, and Nova still sends no CORS headers. No route, asset, state or token is served under a foreign Host. Safety review gate 0.9.
- **Rejected:**
  - 200 with the UI under the foreign Host: exactly the rebinding exposure D9 forbids, and the UI would run under the wrong origin.
  - A 511 status: clients treat it like a redirect but give it no Location to open.

### D4. No portal release (changed by 0.7)
The earlier design had `POST /api/v1/setup/portal-done`, a 4-entry release table and "internet OK" probe answers for released clients, so the OS would close its window and keep the network validated. Removed:
- **Android (0.3, F21):** after the release Android sent no new probe and the window stayed open; Chrome reached 192.168.4.1 with mobile data on without it (F23). The `intent:` escape closes the window and marks the network connected by itself (F35).
- **Apple (F36):** the upstream escape works against a firmware that answers every probe with a redirect, so it needs no probe success. Whatever F28 turns out to be, the sheet keeps "Continue here".
- **Gain:** one unauthenticated route, a table, a per-client state and an invariant less on the safety path; about 100 B of heap and some image.
- **Cost:** a phone that did not take the escape keeps the network "captive": it may show a "sign in to network" notice again (F40 → 7.1). Laptops (Windows "No internet") were already accepted.
- **Not blocked:** a release can come back later as an additive route if group 7 or 5.2 shows a need.
- **Options:** (a) **no release, chosen**; (b) keep the release for Apple only: rejected, it rests on F28, which nobody can check before 5.2, and the fallback works without it.

### D5. Live Wi-Fi join, on both interfaces (changed by 0.7)
- **Route.** `POST /api/v1/installer/wifi-join {wifi_ssid, wifi_psk?}`.
  - **Access.** Installer session, on the access point and through the station (owner decision 2026-12-17: a Wi-Fi change through the station applies without a restart).
  - **Body.** `wifi_ssid` and an optional `wifi_psk`, checked by the configuration's rules (`config::validate`): over 32 or 63 bytes is 400 `invalid_body`; an empty SSID, a control character, or a password that is neither `""` nor 8–63 printable ASCII is 422 `invalid_field` with the field. An absent `wifi_psk` keeps the stored password, and is accepted only when `wifi_ssid` equals the stored SSID (a rejoin of the stored network); for any other SSID an absent `wifi_psk` is 422 `invalid_field` `wifi_psk` (Review 0.8 R3: the stored password is never offered to another network). `""` means an open network. **The check is made where the password is used** (safety review 0.9 S2): the mailbox carries `Option<Secret>`; the `wifi` task, when it takes a request with `None`, fills it from its own current station credentials (those loaded at boot or set by the last successful join, which equal the stored ones, I8) only if their SSID equals the requested one; otherwise it refuses the take and the handler answers 422 `invalid_field` `wifi_psk`. The handler's own check is only an early answer, so a join that completes between that check and the take cannot hand the old network's password to another SSID.
  - **Hand-off.** The handler validates, then hands `(n, ssid, Secret psk, via_station)` to the `wifi` task through a depth-1 numbered mailbox boxed on the heap, the scan pattern (F13). It answers 202 `{join: n}` once the task has taken the request, and 503 `busy` at once while the radio owner is not free for a join (below). The 202 does not wait for the outcome. **The handler waits at most 2 s for the take** (Review 0.8 R5): past that it withdraws the request; a withdrawal that succeeds answers 503 `busy`, one that finds the request already taken answers 202, so a join never runs without its number reaching the handler.
  - **Admission** (Review 0.8 R4, F44). The task publishes a join flag of its own, separate from the scan gate's "idle": a join is admitted only when no scan, join, station attempt or radio retry runs **and** the scan cool-down is over (`connect_hold_until_ms` is `None`), because the driver may still be scanning then. The 3 s scan spacing does not apply to a join.
- **Sequence in the `wifi` task.** Each step is bounded; an outcome is published at most 63 s after the hand-off (1 + 2 + 30 + 15 + 5 + 10 s), or the unit restarts with none (step 5).
  1. Publish `join {n, joining}`. **Through the station only:** wait 1 s (`JOIN_GRACE`) so the 202 leaves before the link is cut (F39). If the station is up, disconnect it (≤ 2 s).
  2. `set_config` with the candidate station in the current mode (station only, or access point and station): the same mode, so no Wi-Fi restart (F9).
  3. `connect_async`, at most **30 s** (`JOIN_CONNECT_TIMEOUT`, F33; the boot path keeps `ATTEMPT_TIMEOUT` 20 s). Reasons (F11, verified L2 and L3): `NoAccessPointFound` → `not_found`; `AuthenticationFailed`, `HandshakeTimeout` and `FourWayHandshakeTimeout` → `wrong_password`; the timeout and anything else → `failed`.
  4. Wait for a station IPv4 address, polled every 250 ms, at most 15 s, else `no_address`.
  5. Store: stage a Wi-Fi-only `SystemUpdate` (new SSID and password; every other field merged from the stored record at staging time, F42) through `installer::stage_system` under the PUT lock. Within 5 s, try the lock and then the staging; a manager `Busy` (a system job of a dropped PUT handler still in flight, F43) is retried in the same window, and `SYSTEM_RESULT` is reset right before each staging attempt, so an earlier PUT's verdict is never read as the join's (F43). The reset and the staging run in one synchronous block on core 0, with no `.await` between them (F47, safety review 0.9 S3): a completion is delivered by the `config` task on the same executor, so none can land between the two. A lock or staging miss at 5 s, or a refused write, is `not_saved`. The `SystemUpdate` is built and staged inside one synchronous `with_config` call, never held across an `.await` (D8).
     **The verdict is awaited for at most 10 s; past that the outcome is unknown** (the staged write still ends, F43), so the task publishes no outcome and requests a patient restart (D6, F16): after the restart the record holds the old or the new settings in full (F15), the station joins whatever is stored, and the UI decides by I14 (Review 0.8 R2). Restoring the previous network here could leave the new one stored and the old one joined, which I8 forbids.
  6. **Success:**
     - the task's station credentials become the candidate;
     - if the access point is running: `WifiPolicy::setup_joined(now)` (access point kept, restart due at `now + 300 s`, D6); otherwise `WifiPolicy::station_connected(now)` as for any association: no restart, nothing else;
     - publish `join {n, joined}`.
  7. **Failure:**
     - disconnect if associated;
     - `set_config` back to the stored or idle station;
     - publish `join {n, failed, reason}`;
     - the policy is left as it was (the scan rule), except that a station that was up before step 1 is reported lost (`station_failed`), so the policy reconnects it at once and the fallback access point is due 60 s later (F12). On a real router the previous network was back 0.1–0.7 s after the verdict (F37).
- **What is stored when the new network fails:** nothing. The previous record stays, and the station goes back to it.
- **Outcome.** `info.network.join = {n, state, reason?} | null`. The number lets the UI ignore any outcome that is not its own join's (I9). Info goes out every 5 s at most (F31), so the UI learns the outcome up to 5 s after it. Measured: 0.6 s for a success, 2.1 s for an absent network, 6.7–7.1 s for a wrong password (F11, F37).
- **`PUT installer/system` carries no Wi-Fi fields** (owner answer Q4). `wifi_ssid` and `wifi_psk` leave the PUT document, so a PUT that carries either gets 400 `invalid_body` like any unknown field (F41) and stores nothing. GET still reports `wifi_ssid` and `wifi_psk_set` (the setup resume rule reads them). `SystemUpdate` becomes one of two merges done by `stage_system` at staging time (F42): a PUT replaces every field but the Wi-Fi pair, which it keeps from the stored record; a join replaces only the Wi-Fi pair. So neither can undo the other, whatever their order (I15). Consequence accepted by the owner: no way to store an out-of-range network or to forget the network other than a factory reset.
- **Options:**
  - (a) **Join then store, on both interfaces, chosen.** A failure leaves the previous network stored and joined; one sequence for both interfaces.
  - (b) Store then join, falling back to the access point on failure (the upstream behaviour). Rejected: a wrong password stays stored, the unit leaves the owner's network for its access point, and a power cut between the steps keeps the wrong network.
  - (c) Keep `PUT` and a restart through the station (`m1-web-ui` 10.8 interim). Rejected by the owner decision.
  - (d) Keep the Wi-Fi fields in `PUT` for the next restart, untested, beside the join. Rejected by the owner (Q4): two paths, one of which stores an untested network.
  - (e) Refuse Wi-Fi fields in `PUT` with a dedicated 422 naming the field. Rejected: it needs the fields kept in the DTO only to refuse them; the existing unknown-field 400 says the same with no code.

### D6. After a join made while the access point is up: the access point lasts until a restart, 300 s plus the waits (a join running at the deadline, ≤ 63 s; the unattended restart's wait for pending writes, ≤ 60 s)
- **Policy.** `WifiPolicy` gets a `keep_ap` flag, set by `setup_joined`. `station_connected` does not switch to station only while it is set, and only a restart clears it. The `wifi` task requests a patient restart (below) when `restart_due_ms` passes. A join with the access point down sets nothing and schedules no restart.
- **Patient restart for the restarts made without a user** (safety review 0.9 S1): the 300 s restart and the restart of D5 step 5 call `restart::request_unattended()`. It waits for the same conditions as `restart::request()` (F16: a snapshot observed after the request, no configuration operation in flight, no user write due, every applied command published; the factory-reset and `otadata` holds), re-checked every 1 s, and is **not cut at 2000 ms**: it is cut only after 60 s (as a power cut would, with a warning), far above the 5000 ms bound of a degraded Off store (`m1-config` D6). So a user's Off sent just before the deadline reaches flash before the restart and is not undone after it. The installer's own restart (S10) keeps the 2000 ms bound: a user is present and asked for it. The rule is sans-IO in `api::reset` beside the existing one.
- **Ending the setup early.** "Open Nova on my network" sends the existing `POST /api/v1/installer/restart`. No new route.
- **Why a restart and not a radio switch to station only:**
  - a radio switch drops and re-associates the station anyway (F12), so it gains no time;
  - a restart applies every pending "at next restart" setting, notably an access-point password changed in setup;
  - it needs no new transition in the policy.
- **Why 300 s** (owner decision Q1): long enough to finish the setup in the browser and tap the button; short enough to bound the exposure of an access point, perhaps with the default password, beside a unit already on the owner's network.
- **Residuals.**
  - A firmware upload through the access point inside those 300 s is cut by the timed restart. The OTA writes the inactive slot, so the old image runs and the upload can be retried.
  - During those 300 s, anyone who joins the access point (perhaps with the default password) reads at user level what any LAN client reads, the home SSID and Nova's LAN address included (`info.network.station`). Accepted: bounded by the 300 s, and no password is ever served (I13).
  - The address overlap of a home LAN on 192.168.4.0/24 is closed by the per-interface address of D3 (safety review 0.9 S4).
- **Rejected:** a new unauthenticated "close access point" route, and an unbounded linger.

### D7. UI flows
- **First portal page** (`?portal`, D3). Before any login, the page offers, in this order:
  - **"Open in browser" (primary).** The link depends on the user agent (UI only):
    - `Android`: `intent://<hostname>.local/#Intent;scheme=http;end` (the hostname from `info`, lowercase), no package, so the default browser opens on `http://<hostname>.local/` (F35; owner answer Q6). On the access point Nova's wildcard DNS answers that name with 192.168.4.1 (F27), so the browser opens the same UI; once the phone is back on the home network, a reload of that page (which Chrome may do by itself, F38) resolves the name by mDNS to the station address and lands on Nova again. **Fallback:** if 7.1 shows that this escape fails on Android 17, the target goes back to `intent://192.168.4.1/#Intent;scheme=http;end` (verified, F35), one constant in the UI;
    - Apple (`iPhone`, `iPad` or `Macintosh` in the user agent; an iPad that reports a Mac user agent falls in the same branch, so no touch test is needed): `/success.html` on 192.168.4.1, a static UI asset whose body is Apple's success page (F36, F49; owner Q7 revised). Under the button, one line: if no browser opens, open one at `http://192.168.4.1` (R13: on a Mac the window may close without opening one; the Mac stays on the access point). It stays on the IP address: Apple resolves `.local` by mDNS only, which the access point does not answer (F48), so Safari would open on a name that does not resolve there (owner answer Q6: `.local` only where it makes sense);
    - any other: no escape link. Windows opens its default browser on the redirect (F49), where the user gets "Continue here", the address with copy, and `.local`.
    - Known limit: a Mac or an iPhone that reaches `/?portal` in Safari itself rather than in the captive window also gets the Apple link, which shows Apple's success page; "Continue here" and the address stay beside it.
  - **"Continue here".** Setup runs in the window.
  - The address `http://192.168.4.1` as selectable text with a copy action, and `http://<hostname>.local`, for when neither works.
  - **Why at the start (owner points 5 and Q2):** the installer token lives in page memory (`m1-api-v1` D11), so a switch later costs a second PIN entry, and only a real browser can follow Nova to its new address. The end page offers the escape again when it runs in the portal window.
- **Wi-Fi step and Settings Wi-Fi section, on both interfaces.** Scan as today, then `wifi-join`. Before sending, the UI notes the join number of the latest `info` (`n_prev`, 0 when `join` is null).
  - **Password member** (R3): absent only when the chosen SSID is the stored one and the field is empty; otherwise the field's value, `""` for an open network (a scanned secured network with an empty field is not sent: the field asks for the password).
  - **503 `busy`** (R4): Nova is in a station attempt (up to 20 s, once per 60 s with a client on the access point), a scan or its cool-down. The UI shows "Nova is busy, waiting…" and sends the same request again every 3 s for at most 30 s, one request at a time (`m1-web-ui` D2), keeping the password in page memory only; then "Try again". No other request retries by itself.
  - "Connecting…" until `info.network.join` carries the join's number with `joined` or `failed`:
  - `wrong_password`: stay, ask the password again (the field was cleared after sending);
  - `not_found`, `no_address`, `not_saved` or `failed`: stay, with the reason and "Try again";
  - `joined`: the setup goes to the end page; the Settings section shows the new network and address. No "applies at the next restart" notice and no "Restart now" for a Wi-Fi change (the `m1-web-ui` 10.8 button stays in the system form).
  - **Link lost during the join** (a channel move on the access point, F10; always through the station, F37): the UI reconnects as after any loss (`m1-web-ui` D2) and reads the outcome from `info`. Through the access point, a reopened portal window resumes on the end page without a login.
- **Through the station, before sending:** the page says that Nova leaves the network for a few seconds, and that if the new network is another one, the page loses Nova: connect this phone to `<ssid>` and open `http://<hostname>.local`.
- **Through the station, after sending:**
  - Nova back at the page's address with the join's outcome: shown as above (success on the same router: about 1 s, F37; failure: the previous network is back within about 10 s).
  - **202 lost** (the request failed on a network error; R6): the UI waits as above, and on reconnection reads `info.network.join`:
    - a number greater than `n_prev` (withdrawn and refused requests consume numbers too, so it is not always `n_prev + 1`; join numbers start at 1 and skip 0 on wrap): it is this join (joins are serialised by `busy`, and nobody else joins within those seconds in practice); shown as above;
    - number still `n_prev`: Nova never took the request: "the change did not apply";
    - `join` null (Nova restarted: step 5, a power cut; or no join was ever taken in this boot): the requested SSID with an address in `info.network.station` is a success **only when it differs from the SSID before the join**; with the same SSID the UI says that Nova is on that network and that the new password is not confirmed; anything else is "the change did not apply", without a reason (I14).
  - No answer within 60 s: the hint above, with the `.local` name; the page keeps checking and never shows a failure without an answer from Nova.
- **End page** (setup, after `joined`):
  - The station address as `http://<ip>/` with a copy action, and `http://<hostname>.local` as the name to remember. Both are on screen from the moment the join succeeded, before any restart (F38).
  - "Open Nova on my network" (installer restart; login first if the page has no token). Its confirmation asks the user to note the address.
  - **Follow, a bonus.** After the restart answer, the page checks `http://<ip>/` every 2 s with `fetch(url, {mode: 'no-cors', cache: 'no-store'})`: any HTTP answer resolves an opaque response, a network error rejects. It sets `location.href` only after a resolve (I12). Local → local is not gated by Chrome (F25). It works when the page survives the network change and is lost when the browser reloads the page from 192.168.4.1 (F38); the noted address covers that case.
  - After 60 s without an answer: the address, the `.local` name, and "connect this phone to <ssid>; Nova's router list shows it as <hostname>". The page keeps checking.
- **Copy.** `navigator.clipboard` when present, else a selected read-only field and `document.execCommand('copy')` (F26). The address always stays visible as selectable text.
- **Switching the page to the station address while the phone is still on the access point** (owner question, Review 0.8 R12): (a) rejected, (b) adopted for Android:
  - **(a) Reach `http://<station ip>/` through the access point.** Impossible with the current design: the access-point stack drops any packet whose destination is not 192.168.4.1, and embassy-net offers no way to accept another address (F45); Nova forwards nothing between its two stacks. Probe 0.6's "no answer" is this. It would take a patched or forked embassy-net (AnyIP plus a route, or a second address), which the crates.io-only rule excludes, and even then a phone with mobile data on is expected to send a non-local address over mobile data while the access point is not validated (unverified). The gain over the shown address and the follow is small.
  - **(b) Open the browser on `http://<hostname>.local/` instead of `http://192.168.4.1/`: adopted for Android (owner answer Q6, 2026-12-17).** On the access point Nova's wildcard DNS answers that name with 192.168.4.1, and on the home network mDNS answers it with the station address (F27, both verified on Android 17), so a browser that reloads the page after the network change (F38) lands on Nova again. The `intent:` escape was verified only towards IP literals (F35), so 7.1 checks the `.local` target first, with 192.168.4.1 as the fallback. Not for Apple (F48). The address and the follow stay either way. Residuals: a hostname changed and pending at the restart makes the reload use the old name (the address shown covers it), and a page under `.local` on the home network trusts whoever answers mDNS for that name, the existing plain-HTTP residual of `m1-api-v1` D9 (the end page already showed `.local`).

### D8. Memory and size (classic ESP32, 4 MB)
| Item | Budget | Basis |
|---|---|---|
| Core-0 statics | **≤ 0 B net, measured +2,720 B margin** (release esp32 96 → 2,816 B; test esp32 768 → 2,368 B). The access point's socket set moves from a 3,576 B `StaticCell` to a heap box. No new task. **Not yet counted (Review 0.8 R7): the growth of the `wifi` task's static future**, which holds the join sequence across `.await`s. Rule: the candidate SSID and password stay in the heap-boxed mailbox slot, the `SystemUpdate` lives only inside the synchronous staging call (D5 step 5), and the driver state held across `.await`s stays under 256 B; task 3.4 records the `wifi` task pool size before and after from the link map, and 3.6 the margins. **Measured by 3.3/3.4/3.7 (esp32, before 3.1): `wifi_task` pool 552 → 584 B (+32 B), `restart_task` 152 → 160 B, HTTP pools unchanged; core-0 statics +304 B in all (`.data` +256 B of switch and pointer tables the linker script keeps in DRAM, `.bss` +48 B): release stack 32,912 → 32,608 B (below the 32,768 B floor until 3.1), test 33,584 → 33,280 B** | F32 |
| Heap at boot | about +5 KB: socket set 3,920 B, DNS socket and 2 × 512 B buffers about 1.1 KB, join mailbox about 140 B. No release table | F32; F19: 97,420 B free, bar 80 KB; measured on the classic chip in 3.6 and 7.6 |
| Transient | join store: one `SystemUpdate` (about 300 B), as a system PUT | F14 |
| Info frame | worst-case `info` frame **914 B** with `network.join` at its widest (number 4294967295, `wrong_password`; 844 B before, +70 B), inside `FRAME_BUF` 2,128 B (measured in 1.6, `the_worst_case_info_frame_fits_the_frame_buffer`) | 1.6 |
| Sockets | access-point stack 5 → **6** (DNS). Station stack 11, unchanged. HTTP connection tasks unchanged | F5, D3 |
| Image | about +12–15 KB release esp32: captive code measured about 9.2 KB with the release table and `portal-done` (now removed), join path and policy about 3–5 KB. Headroom 95,680 B on 8ff8635 | F18, F32; measured in 3.6 |
| UI | about +3–6 KB embedded (first portal page, join states, station-side wording, end page, follow, copy fallback, `success.html`, FR and EN strings), inside the 20,275 B spare | F18; measured in 5.6 |

### D9. How the deltas are written
- All four capabilities are in flight:
  - `network` and `http-server` (`m1-firmware-integration`; `network` also has ADDED requirements from `m1-web-ui`);
  - `local-api` (`m1-api-v1`);
  - `web-ui` (`m1-web-ui`);
  - `config` (`m1-config`, complete but not archived; Review 0.8 R1).
- Following `m1-web-ui` D9, new behaviour is ADDED under new requirement names, and requirements whose text changes are MODIFIED in full:
  - `network` "Station uses the stored Wi-Fi settings" and "Provisioning access point starts when the station cannot";
  - `http-server` "Embedded UI assets carry security and cache headers";
  - `local-api` "Installer system resource applies at restart" (owner answer Q4) and "Allowed host names" (safety review 0.9 S4: the device address per interface);
  - `web-ui` "First run sets up the unit over the access point", "Setup resumes on a claimed unit that is not set up", "The Wi-Fi section scans and accepts a hidden network" and "Credentials do not linger in the browser";
  - `config` "Installer, system and credential changes are stored before they apply" (Review 0.8 R1: the station network set by a join is tried before its write and adopted only after it, and applies without a restart).
- **Archive order:** after `m1-config`, `m1-firmware-integration`, `m1-api-v1` and `m1-web-ui`. `openspec validate --strict` passes now and reports that archive needs the base specs.
- `local-api` "Cross-origin requests are refused" is not modified: it covers API routes, whose 403 stays.
- `api_version` stays at 1: API v1 is unpublished (owner rule: no bump before release), so the narrower `PUT installer/system` document needs no bump either.

## Failure modes

Steps that act × what can go wrong. "Unchanged" means the state before the step.

| Step | Error | Power cut | Restart request | Concurrent request | Client gone or cancelled | Stale or reordered input |
|---|---|---|---|---|---|---|
| S1 DHCP ack with DNS option | Ack not sent: the client retries DHCP | Leases are in RAM; clients re-lease after boot | As power cut | `edge-dhcp` serialises in one task | Lease expires after 600 s | A forged hardware address can take the leases: accepted residual (`m1-firmware-integration` D10) |
| S2 DNS reply | Parse error: no answer, the client retries. A socket error is logged and the loop goes on: the DNS loop never returns; if either half of the `select` ever ended, the `ap_dhcp` outer loop re-binds both after its pause (`firmware/esp32/src/ap_dhcp.rs:56-70`) | Nothing stored | As power cut | One socket, one datagram at a time; excess datagrams dropped | Nothing held | A reply always names 192.168.4.1 |
| S3 Captive answer | Write error: the connection is dropped, the OS re-probes | Nothing stored | As power cut | Each answer closes its connection, so a probe holds a task for one write | The guard's write bound (2 s) cuts it | Stateless: the answer depends only on the request |
| S4 Join hand-off and grace (through the station) | 202 not delivered: the join still runs; the UI decides from the next join number or `info.network.station` (I14). Not taken within 2 s: withdrawn, 503 `busy`; already taken: 202 (R5) | Nothing stored | Restart proceeds: nothing stored | Scan, second join or station attempt: 503 `busy` at once | The join runs to its end; the outcome stays in `info` | The grace starts when the task takes the request, so a slow client cannot hold the radio |
| S5 Join: disconnect, candidate config, connect | Refused config or a failed or timed-out connect (30 s): `failed` with a reason, previous network restored, nothing stored | Nothing stored: after boot the previous network is joined, or setup resumes at the Wi-Fi step | Restart proceeds: nothing stored | As S4 | As S4 | Outcome tagged with its number; the UI ignores other numbers (I9) |
| S6 Wait for an address | 15 s with no address: `no_address`, disconnect, restore | As S5 | As S5 | As S5 | As S5 | As S5 |
| S7 Store the system record | Lock or staging not done in 5 s (manager `Busy` retried, F43), or a refused write: `not_saved`, disconnect, restore (I8). No verdict in 10 s: no outcome, restart; the record is old or new in full and decides the network (R2) | Record is old or new in full (F15). New: boot joins it, the access point stays down. Old: the previous network, or setup resumes | The restart service waits for the write, up to 2000 ms (F16); past that, as a power cut | Serialised with system and limits PUTs by the PUT lock; last writer wins. A factory reset in progress refuses the staging: `not_saved`. A system PUT carries no Wi-Fi fields; `stage_system` merges each write with the stored record at staging time, so a PUT keeps the joined network and a join keeps the PUT's other fields (I15) | Unaffected (the `wifi` task owns it) | The stored SSID and password are the join's own, taken from the request slot |
| S8 Restore after a failure | Refused config: retry after `RADIO_RETRY` 5 s, as today. The previous network unreachable: the normal retries, and the access point 60 s after the restore (F12) | Nothing stored | Restart proceeds | Requests get `busy` until the restore ends | n/a | Restores the credentials loaded at boot or set by the last successful join, never the candidate |
| S9 Access point kept, restart due at 300 s (join with the access point up only) | The patient restart cannot fail; it waits up to 60 s for pending writes, then cuts. A user write (Off, a limit) at the deadline is stored before the restart: the patient mode re-checks every 1 s and is not cut at 2000 ms, so the Off survives (D6, safety review 0.9 S1). A join still running at the deadline delays the request until it ends (at most 63 s): the task checks the deadline in its main loop (R9) | Boot with the stored network: access point down | An earlier restart supersedes it; the deadline is RAM | A later successful join resets the deadline to its own `+300 s` | n/a | The deadline is monotonic time |
| S10 Installer restart from the end page | Existing route semantics | — | Idempotent with S9 | Existing restart service | 202 written first, then restart (`m1-firmware-integration` D12) | — |
| S11 UI follows to the new address | Address never answers: the 60 s hint, link and `.local` stay | n/a | Unit restarts again: the check continues | Each check is independent | Page closed or reloaded by the browser (F38): the address was on screen before the restart | Navigation only after an answer from that exact address (I12). An address that now belongs to another device also answers: accepted, the address is seconds old and the router kept Nova's lease (F38) |
| S12 UI waits for a station-side outcome | Nova never back at the page's address: the 60 s hint with `.local`, no failure shown | n/a | Unit restarted meanwhile: `join` is null, the UI decides from `info.network.station` (I14) | Another installer's join: a different number, ignored (I9) | Page closed: the change applies or not on its own; nothing waits on the page | An outcome under another number is ignored; with the number lost, only the station SSID and address count (I14) |
| S13 UI on the access point, join with no outcome (D5 step 5 restart) | Nova gone from 192.168.4.1 (the record stored the new network, so the access point stays down after the restart): after 60 s the same hint as the station side, with `.local` and the chosen SSID; no failure shown | n/a | The restart itself: `join` null afterwards, I14 | n/a | Page closed: the record decides on its own | Only the station SSID and address count (I14) |

**Safety argument.** None of these steps sends RAPI, changes a cap or a gate, or stores anything but the `system` record. A join cuts the station link for 0.6 s (success) up to about 63 s plus the restore (failure, worst case): MQTT, meter feeds and the API pause as on any Wi-Fi outage, and the existing expiry rules apply (stale data never raises the current); the controller keeps its own limits. The rebinding protection loses nothing: the only new answers under a foreign Host are body-free redirects, through the access point only. Every new action needs the installer session; an access-point client without it gets user level, as today. The 300 s exposure after a join with the access point up is the setup's existing exposure (`m1-firmware-integration` D10), bounded in time. A restart during a charge is a mandatory L2 scenario ("Nova reboot").

## Invariants

Each one has a test task.

| # | Invariant | Task |
|---|---|---|
| I1 | Through the station, a request with a non-allowed Host gets 403 and is never redirected | 1.3 [L1], 4.1 [L2] |
| I2 | Through the access point, a request with a non-allowed Host receives no byte of Nova data: its body is empty | 1.3 [L1 proptest over method × path × host], 4.1 [L2] |
| I3 | Paths under `/api/` and `/debug/` keep the 403 for a non-allowed Host on both interfaces | 1.3 [L1], 4.1 [L2] |
| I4 | A join requested through the station does not disconnect the station earlier than 1 s after the `wifi` task took the request (L1); its 202 reaches the requester on a healthy LAN (L2, L3) | 2.3 [L1 virtual clock], 4.2 [L2], 7.7 [L3] |
| I5 | The DNS reply never panics and never exceeds 512 B on any input; every A/IN answer is exactly 192.168.4.1 | 1.2 [L1 proptest] |
| I6 | No DNS answer and no captive answer is served through the station interface | 1.3 [L1], 4.1 [L2] |
| I7 | The system record changes on a join only after association and an address | 2.3 [L1], 4.3 [L2] |
| I8 | The station stays on a joined network only while that network is stored; after a failed join it is back on the network stored before the join, or retrying it; when the store's verdict is unknown the unit restarts instead of restoring | 2.3 [L1], 4.2, 4.3 [L2] |
| I9 | An outcome is never reported or shown under another join's number | 1.6 [L1], 5.2 [L1 UI] |
| I10 | A failed join leaves the policy's next attempt time unchanged; a station that was up is reconnected at once | 2.2 [L1 proptest] |
| I11 | After a successful join with the access point up, a restart is requested 300 s after the last such success (a later success resets the deadline, D6), or when a join running at that moment ends, and only one; after a successful join with the access point down, no restart is scheduled | 2.2 [L1], 4.2, 4.4 [L2] |
| I12 | The UI navigates to the new address only after a request to it was answered | 5.4 [L1 UI, Playwright] |
| I13 | Neither the Wi-Fi password nor the access-point password appears in any response, `info` document or log line, and the candidate password is wiped from the heap mailbox slot when its join ends, whatever the outcome (safety review 0.9 S7) | 1.5 [L1], 2.3 [L1], 4.3 [L2 console scan] |
| I14 | Without its join's number, the UI takes the first join numbered above `n_prev` as its own; with no join in `info`, it shows a Wi-Fi change as applied only when `info.network.station` names the requested SSID with an address and that SSID differs from the one before the join; it never shows a failure without an answer from Nova | 5.2 [L1 UI] |
| I15 | A system PUT never changes the stored Wi-Fi SSID or password, and a join never changes another system field, in either order | 1.7 [L1 proptest over both orders], 4.5 [L2 refusal] |
| I16 | A join's connect never starts while a scan runs or during the scan cool-down (the driver may still be scanning) | 2.1 [L1] |
| I17 | A join never offers the stored password to an SSID other than the stored one, even when another join completes between the handler's check and the take | 1.5 [L1], 2.3 [L1] |
| I18 | A user write made before a restart this change requests without a user (300 s, D5 step 5) is stored before that restart, unless it takes longer than 60 s | 3.7 [L1], 4.4 [L2] |
| I19 | Through the station, Host or Origin 192.168.4.1 is refused; through the access point, the station address is refused | 1.3 [L1], 4.1 [L2] |

## Risks / Trade-offs

- **The `intent:` escape differs on other Android versions or browsers (F35)** → "Continue here", the address and copy stay on the page; 7.1 and 5.2 check more phones.
- **The Apple escape does not work on Nova (F36)** → setup runs in the sheet ("Continue here"); the end page shows the address and `.local` before the restart. Checked in `v1-real-charger-validation` 5.2.
- **Android shows a "sign in" notice again during the setup in Chrome (no release, D4)** → cosmetic; recorded in 7.1. Fix if needed: an additive release route.
- **The browser reloads the end page during the restart (F38)** → the address and `.local` were on screen before the restart; the follow is a bonus.
- **A Wi-Fi change through the station to another LAN loses the page** → the page says so before sending and names the `.local` address; the unit is on the network the installer chose, as with a restart.
- **A wrong network that accepts the password through the station (for example an isolated guest network)** → the unit lands there, as with `PUT` and a restart today; recovery as today (the network's own admin page, or a factory reset).
- **Phones drop when the access point moves to the station's channel (F10)** → measured gap 4–13 s with the phone staying associated; the UI reconnects and resumes. A join that moves the channel is checked in 7.5.
- **Background app traffic fills the 3 access-point connection tasks (D1)** → captive answers close at once; measured idle load is low (F29); 7.6 checks 10 min.
- **A strict private DNS or VPN client gets no portal** → it types 192.168.4.1, as today.
- **Windows shows "No internet" on the access point** → accepted: Windows still opens the browser on the redirect.
- **Firefox before the `generate_204` endpoint** → its `canonical.html` and `success.txt` probes get the redirect, so Firefox shows a login bar. Accepted.

## Migration Plan

- No data migration. The `system` record format is unchanged.
- `api/openapi.yaml` gains `installer/wifi-join` and `info.network.join`, and the `PUT installer/system` document loses `wifi_ssid` and `wifi_psk` (owner answer Q4). API v1 is unpublished, so `api_version` stays at 1 (owner rule).
- Rollback: OTA to the previous image. The stored settings are read by it as before.

## Review 0.8 (fresh architect, 2026-12-17)

Scope: coherence with `m1-firmware-integration` D10–D14, `m1-api-v1` D9 and D11, `m1-web-ui` D2, D7 and D10; missing cases; feasibility on the classic ESP32 4 MB; task granularity and test oracles; a challenge of the 2026-12-17 decisions; the owner's question on reaching the station address through the access point. Every finding is answered below; the design, the spec deltas and the tasks were changed where the answer was clear.

| # | Severity | Finding | Answer |
|---|---|---|---|
| R1 | High (spec coherence) | `m1-config` "Installer, system and credential changes are stored before they apply" says system settings take effect only after their write and apply at the next restart (F46). The join tries the network before the write and applies it at once: the two requirements contradict each other, and archiving would leave the base spec wrong | New `config` delta MODIFYING that requirement in full: the station network of a join is tried live, adopted only once its record is written, and applies without a restart; a failed join or write leaves the stored and running network as before. D9 lists it; archive after `m1-config` too |
| R2 | High (I8 broken) | D5 step 5 ended a 10 s completion wait with `not_saved` and a restore, but the staged write still ends after it (F43): the record could hold the new network while the station went back to the old one, and the next boot would join the new one, against I8 and the scenario "Store fails after association". Also: a manager `Busy` (a dropped PUT handler's job still in flight) was a spurious `not_saved`, and resetting `SYSTEM_RESULT` only once could read that PUT's verdict as the join's | Step 5: `Busy` retried inside the 5 s window, `SYSTEM_RESULT` reset right before each staging attempt; no verdict in 10 s → no outcome, `restart::request()`, the record (old or new in full, F15) decides; the UI decides by I14. S7 and I8 updated; spec scenario "Store verdict lost" added; tests in 2.3 |
| R3 | Medium (credential exposure) | "An absent `wifi_psk` keeps the stored password" applied to any SSID: picking another network with an empty field offered the home password to it. An open network then fails, and a hostile access point with a chosen SSID gets a handshake to attack the home password offline | Absent `wifi_psk` accepted only for the stored SSID, else 422 `invalid_field` `wifi_psk`; the UI sends `""` for an open network. New I17; `local-api` body requirement and `web-ui` "Credentials do not linger" scenario changed; tests in 1.5, 5.2 |
| R4 | Medium (missing case) | Join admission reused "a scan, a join or a station attempt runs". It missed the scan cool-down, when the driver may still be scanning (F44), and the published scan "idle" also carries the 3 s spacing, which would refuse a join right after a scan. The UI's answer to a join `busy` was unspecified, while on a configured unit in fallback a station attempt runs up to 20 s every 60 s | A join flag of its own: no scan, join, attempt or radio retry, and no cool-down; no spacing (D5 "Admission", I16, task 2.1). The UI re-sends the same join every 3 s for at most 30 s on `busy`, then offers "Try again" (D7; `web-ui` scenario "Join while Nova is busy"; task 5.2) |
| R5 | Medium (bounded waits) | The handler answered 202 "once the task has taken the request" with no bound on that wait, which would hold one of the 3 access-point connection tasks (one is the stream) | The handler waits at most 2 s for the take, then withdraws: withdrawn → 503 `busy`, already taken → 202 (D5 hand-off, S4, task 3.3) |
| R6 | Medium (wrong success shown) | I14's fallback ("the requested SSID with an address is a success") shows a password change of the current network as applied when the 202 was lost and the new password failed: Nova is back on the same SSID with the old password | The UI notes `n_prev` before sending; with the 202 lost, join `n_prev + 1` is its own; the SSID rule is used only when `join` is null and only for an SSID that differs from the previous one; same SSID → "on that network, new password not confirmed" (D7, I14, spec scenario updated, task 5.2) |
| R7 | Medium (feasibility) | D8's "≤ 0 B net core-0 statics" did not count the `wifi` task's static future, which will hold the join sequence across `.await`s (SSID 32 B, password 64 B, a `SystemUpdate` of about 300 B if held) on a margin of 2,816 B (release) and 2,368 B (test) | Rule in D8: candidate credentials stay in the heap mailbox slot, the `SystemUpdate` only inside the synchronous staging call, driver state across `.await`s under 256 B; 3.4 records the pool size before and after |
| R8 | Low (test oracle) | 7.6 measures the captive load with the phone idle on the access point, but the `intent:` escape marks the network connected (F35), after which background apps may send more traffic to Nova than measured in 0.3 | 7.6 measures after the escape too |
| R9 | Low (wording) | I11 "at most 300 s" is false when a join runs at the deadline (the task checks the deadline in its main loop) | I11 and S9 say "300 s, or when a join running then ends (≤ 63 s)" |
| R10 | Low (test mapping) | Scenarios without a test: "Access point kept after a setup join" (L2), "Power cut during a join", "Phone joins the access point" (DHCP option), "Network changed by a join" (another network) | 4.3 checks 192.168.4.1 after a good join; 2.3 asserts one staging call per join (atomicity is `m1-config`'s, F15); 3.1 asserts the DNS option in an L1 test of the server options, the over-the-air check is 7.1; another network is L3 (7.5, 7.7 c) |
| R11 | Low (safety note, no change) | The unattended 300 s restart can come during a charge started after setup step 3 | A Nova restart is not "charging stopped": the link resyncs from the controller (`m1-firmware-integration` D9) and "Nova reboot" is a mandatory L2 scenario. Flagged to 0.9 |
| R12 | Owner question (decided Q6) | Could the phone, still on the access point, reach Nova at its station address so the page switches before the access point goes down? | No, not with the current design: the access-point stack drops packets for any address but 192.168.4.1 and embassy-net cannot be told otherwise; nothing forwards between the stacks (F45). It would need a patched embassy-net (excluded) and a phone that routes that address to the access point (doubtful with mobile data on, unverified). Not worth it for v1 (D7 option a). A cheaper route to the same goal, the escape to `http://<hostname>.local/`, is Q6 |
| R13 | Low (decided Q7, revised the same day: Mac included) | Q5 sends Mac user agents to `/success.html`, but F36 was checked on an iPhone only; on macOS the captive window may just close without opening a browser, leaving the user with no page | Q7, recommendation: iPhone and iPad only (an iPad that reports a Mac user agent is told apart by touch support); a Mac gets no escape link, as other desktops. The address and copy stay either way |

**Decisions challenged and kept** (no change):
- **Live join through the station with a 1 s grace.** A stronger option, waiting until the 202 is acknowledged before the disconnect, needs a second signal from the handler to the task; rejected, because a lost 202 is now decided by the next join number (R6), and F39 is measured in 4.2 and 7.7.
- **30 s connect bound.** It covers the 20.9 s of esp-emu and the 7 s of a real router (F33, F11); the boot path keeps 20 s.
- **Restart only after a join made with the access point up (D6).** Coherent with `m1-firmware-integration` D10 (the access point stops when the station is up) and needed so that settings applied at restart (access-point password, hostname) take effect; a station-side join has no access point to close.
- **No `portal-done`, no release table (D4).** Sound: Android never re-probed (F21), and the change adds no unauthenticated route.
- **Escape link picked from the user agent (D7).** UI only, and "Continue here", the address and copy are always shown; the Mac case was dropped by the owner (Q7).
- **Wi-Fi fields refused by `PUT installer/system`; the join is the only way to set the network.** Consistent with `deny_unknown_fields` (F41); a hidden network is joined by the manual SSID (owner: hidden join already tested, task 7.8 dropped).
- **Write-time merge (I15).** Holds: the manager runs one system job at a time and completions reach `SYSTEM_RESULT` with no interleaving on core 0 (F43); the only gap was the `Busy` path of R2.

**Coherence checked, no finding:**
- `m1-firmware-integration` D10–D14: the join keeps the radio mode (F9), the 4-client cap and the 60 s retry rule; DHCP and mDNS (D11) are untouched on the station; the access point has 3 HTTP tasks (`firmware/esp32/src/net.rs:43`) with at most 1 stream through it (D12), and captive answers close at once; the debug override of 3.5 is in `test` images only (D13); the release gate is 1,172,864 B (`firmware/esp32/build.sh:18,69`).
- `m1-api-v1` D9 and D11: the guard is unchanged on the station and for API paths; the new station address is an allowed name as "a current IPv4", which the follow uses; the token stays in page memory, so the escape comes first, and the 300 s restart ends the sessions (the end page asks the PIN only for its restart).
- `m1-web-ui` D2, D7, D10: one request at a time, the reconnect ladder and the first `info` after reconnecting give the outcome; D7's restart flow is replaced by the deltas; the join reuses D10's mailbox pattern (R4, R5). `m1-web-ui` D2 still says the access point has 2 connections (it has 3 since D19): not this change's to fix.
- Classic chip: statics measured +2,720 B (F32) less R7's growth; heap about +5 KB against 97,420 B free and the 80 KB bar (F19); access-point sockets 5 → 6.

## Safety review 0.9 (safety-reviewer verdict FIX, 7 findings; folded by the architect, 2026-12-17)

0.9 stays open until the re-pass.

| # | Severity | Finding | Resolution |
|---|---|---|---|
| S1 | Medium | The restarts made without a user (the 300 s one, D6; the lost-verdict one, D5 step 5) went through `restart::request()`, which cuts after 2000 ms, while a degraded store may take 5000 ms (`m1-config` D6): an Off sent just before the deadline could be lost, and the stored Normal would resume after the restart | Patient restart `restart::request_unattended()` (D6): the same conditions re-checked every 1 s, cut only after 60 s. S9 has the "user write at the deadline" cell; I18; task 3.7 (rule, L1) and 4.4 (L2: a charge running, Off sent 1 s before the deadline; after the restart the mode is Off, no `$FE` is sent, and the first `$SC n V` is at most the target before the restart). The reviewer's oracle said "no `$FS`"; with Off already applied before the restart, the frame that would undo it is the resume `$FE`, so the test asserts no `$FE` (and records any `$FS`, which only repeats the Off) |
| S2 | Medium | I17 was checked in the handler and used later: a join completing between the check and the take could hand the old network's password to another SSID | The mailbox carries `Option<Secret>`; the `wifi` task fills `None` from its own current credentials only for the same SSID, else refuses the take, and the handler answers 422 `wifi_psk` (D5 body). Test in 2.3 with a join completing between the check and the take |
| S3 | Medium | R2's per-attempt reset of `SYSTEM_RESULT` was safe only if nothing can deliver a completion between the reset and the staging | Stated: one synchronous block on core 0, no `.await` between them; the `wifi` task, the `config` task and the HTTP tasks share core 0's executor (F47). The 2.3 store trait has one operation for reset-and-stage, so the driver cannot split them |
| S4 | Low | With the access point kept beside a connected station, a home LAN on 192.168.4.0/24 makes the LAN host 192.168.4.1 a valid Host and Origin on the station side; access-point clients (perhaps on the default password) read the home SSID and LAN address | Per-interface device address in the allow-list (D3, I19; `local-api` "Allowed host names" MODIFIED; tasks 1.3, 3.2, 4.1). The read of `info.network.station` by access-point clients for at most 300 s is a recorded residual (D6, proposal "Safety impact") |
| S5 | Low | Missing tests: the DNS half of I6 through the station; `scenario_wi_fi_join_write_refused`; a property test of the join driver | 4.1 sends a DNS query through the station's UDP forward (F30) and expects no answer; 2.3 gets the scenario and a proptest over random step results and delays, `Busy` sequences and verdict delays, for I4, I7, I8, I11, I17 and the "outcome within 63 s, or a restart with none" bound |
| S6 | Low | The `local-api` join route's `busy` causes omitted the radio retry | Added |
| S7 | Low | S2 said nothing of the DNS loop's end; no row for R2's restart seen from the access point; the candidate password stayed in the heap slot after its join | S2: the loop never returns, and the `ap_dhcp` outer loop re-binds both halves if one ends. Row S13 and a `web-ui` scenario: the access-point page shows the same 60 s hint with `.local`. I13: the slot's password is wiped when its join ends (tasks 3.3, 2.3) |

## Open Questions

- **Q1 (owner) — decided 2026-12-17: 300 s.** Restart delay after a join with the access point up (D6).
- **Q2 (owner) — decided 2026-12-17: yes.** The browser offer comes on the first portal page as well as at the end (D7).
- **Q3 — answered by 0.3:** no release moment, no release (D4).
- **Q4 (owner) — decided 2026-12-17: no.** `PUT installer/system` stops accepting `wifi_ssid` and `wifi_psk`; the join is the only way to set the station network (D5).
- **Q5 (owner) — decided 2026-12-17: yes.** The UI picks the escape link from the user agent (`Android` → `intent:`, Apple → `/success.html`, others → none) (D7); narrowed by Q6 and Q7.
- **Q6 (owner, Review 0.8 R12) — decided 2026-12-17: yes.** On Android, "Open in browser" targets `http://<hostname>.local/` (`intent://<hostname>.local/#Intent;scheme=http;end`); 192.168.4.1 is the fallback only if 7.1 shows the `.local` escape fails on Android 17. The Apple escape stays on 192.168.4.1, because iOS resolves `.local` by mDNS only (F48) (D7).
- **Q7 (owner, Review 0.8 R13) — decided 2026-12-17: yes, then revised the same day.** First answer: the Apple escape for iPhone and iPad only. Revised by the owner: the `/success.html` trick is reported to work on macOS too, so the Apple branch covers the Mac (`Macintosh` in the user agent), with a one-line hint under the button for a window that closes without opening a browser; Windows opens the browser by itself and gets no link (F49, R13, D7). The Mac case is unverified → `v1-real-charger-validation` 5.3.
