# Design

## Context

See proposal.md (Why). Today:
- **Access point.** It is up with no stored SSID, or after 60 s without a station, always beside a station interface (`m1-web-ui` D10, F-I7). It sits on 192.168.4.1/24 with its own embassy-net stack, 3 HTTP connection tasks and an `edge-dhcp` server that announces the access point as router and no DNS server.
- **Host guard.** Every route, UI assets included, refuses a Host that is not allowed with 403, on both interfaces (`m1-api-v1` D9).
- **First run.** The last step stores the network with `PUT installer/system`, then asks for a restart and shows `http://<hostname>.local` (`m1-web-ui` D7).

Crates touched:
- `crates/api`: captive decisions, the DNS reply wrapper, routes and DTOs (`no_std`, host-tested);
- `crates/config::wifi`: join gate and policy (`no_std`, host-tested);
- `firmware/esp32`: glue only;
- `web-ui`.

## Goals / Non-Goals

Goals:
- the phone opens the setup page by itself;
- a wrong Wi-Fi password is reported while the phone is still on the access point;
- the browser ends on Nova's station address with nothing typed;
- the station side is unchanged.

Non-goals (beyond the proposal's Out of scope):
- per-OS user-agent sniffing;
- a hostname-based redirect (`.local` is shown, never relied on);
- any change to the access-point password, client cap or lease rules;
- making the portal work for a client that uses its own DNS (VPN, strict private DNS, DoH with no fallback). Such a client types `192.168.4.1`, as today.

## Facts and assumptions

Every decision below rests on these rows. "unverified" rows that a decision depends on have a probe in tasks group 0.

| # | Claim | Evidence | Status |
|---|---|---|---|
| F1 | `edge-dhcp` 0.8.1 `ServerOptions` has public `dns: &[Ipv4Addr]` (option 6) and `captive_url: Option<&str>` (option 114) | `~/.cargo/registry/…/edge-dhcp-0.8.1/src/server.rs:24-31,150-165` | verified (source) |
| F2 | `edge-dhcp`'s `Lease { mac, expires }` fields are private. `io::server::run` loops internally, with no hook per acknowledgement. `ServerOptions::process` (public) yields `Action::Request(ip, mac)` | `server.rs:7-19,52`; `io/server.rs:56-80` | verified (source) |
| F3 | `edge-dhcp` keeps a lease per hardware address until it expires. It hands out never-leased addresses first and reuses an expired one only when the range is used up. A Release or Decline frees the address at once | `server.rs:204-265` | verified (source) |
| F4 | Nova's access-point DHCP announces the access point as router and no DNS server (600 s leases, `.2`–`.5`) | `firmware/esp32/src/ap_dhcp.rs:9-11,32-52` | verified (code) |
| F5 | The access point's stack has a static 192.168.4.1/24, no gateway and no DNS servers. Its `StackResources<5>` is a `StaticCell` in `.bss` (its DNS socket, DHCP and 3 HTTP) | `firmware/esp32/src/net.rs:38-48,153-165` | verified (code) |
| F6 | An HTTP connection task knows its interface by its slot: `ap_task` serves slot `STA_HTTP_TASKS + id`. `TcpSocket::remote_endpoint()` gives the peer address | `firmware/esp32/src/http.rs:366-373`; `embassy-net-0.9.1/src/tcp.rs:400` | verified (code, source) |
| F7 | `check_host_origin` answers 403 `origin_rejected` for a missing or non-allowed Host on every route. 192.168.4.1 is an allowed name only while `wifi::ap_running()` | `crates/api/src/guard.rs:36-80`; `firmware/esp32/src/http.rs:694-700` | verified (code) |
| F8 | The UI asset lookup ignores the query string, and `/` is `/index.html` | `crates/api/src/ui.rs:28` | verified (code) |
| F9 | esp-radio `set_config` stops and restarts Wi-Fi only when the mode changes. With the same mode, the access-point configuration is re-applied only if it changed | `esp-radio-1.0.0-rc.0/src/wifi/mod.rs:3421-3530,4066-4075` | verified (source); L2 probe 0.1, 2026-12-17: with a client associated, `set_config` in the same mode returned `Ok` at +0 ms and the client stayed associated (F34) |
| F10 | esp-radio's access-point config sets `csa_count: 3`. ESP-IDF announces a channel switch for 3 beacons when the station moves the access point to its channel. Whether phones follow it or drop | `mod.rs:4049` | field verified (source); phone behaviour **unverified → 0.5** |
| F11 | `connect_async` returns `Failed(DisconnectedInfo { reason })`. The `DisconnectReason` values include `NoAccessPointFound` (201), `AuthenticationFailed` (202), `HandshakeTimeout` (204) and `FourWayHandshakeTimeout` (15). Which reason a wrong password gives on a real router | `mod.rs:649-800,3820-3866` | enum verified (source). On esp-emu: absent SSID → `NoAccessPointFound` after 2.1 s; wrong password → `HandshakeTimeout` after 20.5–21.0 s (never within 20 s, F33): **verified (L2 probe 0.1, 2026-12-17)**. Real router: **unverified → 0.5** |
| F12 | The `wifi` task is the sole radio owner and loads its credentials once at start. With the access point wanted, `station_connected` switches to station only (a Wi-Fi restart that drops the association) | `firmware/esp32/src/wifi.rs:195-240`; `crates/config/src/wifi.rs:144-157` | verified (code) |
| F13 | Scan hand-off pattern: a depth-1 numbered mailbox boxed on the heap at boot. The handler answers `busy` at once and never waits on the radio owner | `firmware/esp32/src/scan.rs:1-30` | verified (code) |
| F14 | The system write path is `installer::stage_system(SystemUpdate { system, keep_psk, … })` under the installer PUT lock (`try_lock`, 503 when held). The verdict is the next system completion | `crates/api/src/installer.rs:408-430`; `firmware/esp32/src/installer_path.rs:20-23` | verified (code) |
| F15 | A record is applied after a restart as its last completed write, whatever the power cuts | `m1-config` spec "Restarts never raise settings", scenario "Random power cuts" | verified (spec, L1 power-cut tests) |
| F16 | `restart::request()` restarts through the restart service. It waits up to 2000 ms for pending configuration writes and the Off persistence, and holds during a factory reset and the `otadata` mark | `firmware/esp32/src/restart.rs:1-50,80` | verified (code) |
| F17 | Core-0 stack margin over the 32 KB floor: release esp32 512 B, test esp32 160 B; 192 B after `m1-debug-console`. Rule: new shared state is boxed on the heap at boot | `m1-web-ui` tasks.md 3.8 note (l.126), design l.590; `m1-debug-console` tasks.md l.39 | verified (link map, recorded) |
| F18 | Release esp32 image 1,076,304 B, gate 1,172,864 B, headroom 96,560 B. UI 71,694 B embedded of 92,160 B | `m1-web-ui` task 9.2 | verified (L1) |
| F19 | Classic chip, access point only, 1 stream and scans: free heap 97,420 B. End-of-M1 bar ≥ 80 KB steady | `m1-web-ui` design "Measured, task 10.5"; `m1-firmware-integration` D14 | verified (L3, owner) |
| F20 | Probe URLs and expected answers. Android and Chrome: `/generate_204` → 204 empty. Apple: `captive.apple.com/hotspot-detect.html` → body "Success". Windows: `www.msftconnecttest.com/connecttest.txt` → "Microsoft Connect Test", plus a DNS check of `dns.msftncsi.com`. Firefox: `firefox-portal-detection.com/generate_204` → 204, or an empty 200 | [SANS ISC 2026-07-21](https://isc.sans.edu/diary/33172); [Firefox docs](https://source.firefox.dev/docs/networking/captive_portals.html) | verified (docs); OS reaction to our answers **unverified → 0.3, 0.4** |
| F21 | Android closes its portal login window by itself once the network validates | [Fortinet tech tip](https://community.fortinet.com/t5/FortiGate/Technical-Tip-Android-Captive-Portal-closes-prematurely-after/ta-p/359933); AOSP mirror commits ([e/OS NetworkStack](https://gitlab.e.foundation/e/os/android_packages_modules_NetworkStack/-/commit/b05739670a5036519ac37cc9eacc0c6fc3a91956)) | secondary sources; **unverified on the owner's phone → 0.3** |
| F22 | Android runs an HTTP and an HTTPS probe. HTTP passing with HTTPS failing is "partial connectivity", and after a portal login the HTTPS probe is skipped. Android then keeps a validated Wi-Fi as the default network | AOSP NetworkStack commit messages (mirror, above) | partly verified; **→ 0.3** |
| F23 | With mobile data on and the Wi-Fi not validated, Android's browser traffic goes over cellular, so a real browser may not reach 192.168.4.1 until the network validates | none read | **unverified → 0.3** |
| F24 | Android Custom Tabs login needs the RFC 8908 API (DHCP option 114, valid HTTPS certificate) and falls back to the legacy WebView otherwise | [source.android.com](https://source.android.com/docs/core/connect/android-custom-tabs-captive-portal) | verified (doc) |
| F25 | Chrome Local Network Access (prompt from Chrome 142) gates requests that go to a more private address space: public → local, anything → loopback. Local → local (192.168.4.1 page → 192.168.1.x) is not gated in the first milestone. The rules cover `fetch()`, subresources and subframe navigation; top-level navigation is not listed | [Chrome blog](https://developer.chrome.com/blog/local-network-access); [LNA guide](https://developer.chrome.com/docs/modern-web-guidance/guides/security/local-network-access) | verified (doc); Android Chrome and iOS Safari **→ 0.6** |
| F26 | `navigator.clipboard` exists only in secure contexts, and `http://192.168.4.1` is not one | [MDN Clipboard API](https://developer.mozilla.org/en-US/docs/Web/API/Clipboard_API); [MDN Secure contexts](https://developer.mozilla.org/en-US/docs/Web/Security/Secure_Contexts) | verified (doc). The `execCommand('copy')` fallback in a portal window and in browsers is **unverified → 0.3, 0.4** |
| F27 | `.local` names: Android's resolver supports mDNS from about Android 12, unevenly across devices; Chrome defers to the OS | [Esper](https://www.esper.io/blog/android-dessert-bites-26-mdns-local-47912385); [chromium-discuss](https://groups.google.com/a/chromium.org/g/chromium-discuss/c/6b0vVreNTvQ) | **unverified on the owner's phones → 0.6** |
| F28 | iOS's portal window cannot open Safari from a link, and shows "Done" once its probe succeeds | none read | **unverified → 0.4** |
| F29 | `edge-captive` 0.8.1 (2026-11-28, `no_std`, no alloc), signature `reply(request, ip: &[u8; 4], ttl: Duration, buf) -> Result<usize, DnsError>`. Behaviour by query type: A/IN gets the address; another type gets NOERROR with no answer; another opcode gets NOTIMP; a parse failure is `Err`. Dependencies `domain ^0.12.1` (0.12.3 already linked through `edge-mdns`), `edge-nal ^0.7` optional (`io`). No `unwrap` outside tests; panic freedom through `domain` not proven | [docs.rs source](https://docs.rs/edge-captive/0.8.1/src/edge_captive/lib.rs.html); [crates.io deps](https://crates.io/api/v1/crates/edge-captive/0.8.1/dependencies); `firmware/esp32/Cargo.toml:121-124` | API verified (source). **Probe 0.2 (L1 host, L2 esp-emu; throwaway branch `probe-0-2`, tree 233ffc6 on 8ff8635):** (1) size: the call `edge_captive::reply` costs **1,968 B** of release esp32 image (1,089,984 B with it, 1,088,016 B with the call stubbed out; the `domain` parser is already linked by `edge-mdns`), under the 6 KB bar of D2, so the hand-written fallback is not needed. The whole DNS loop, with `edge-captive` inlined, grows the `ap_dhcp` task's poll function from 6,273 B to 10,037 B. (2) no panic: a scratch host proptest of the same wrapper (`dns_reply`: drop above 512 B, output buffer 512 B, TTL 10 s) over 10^6 cases, 400,000 arbitrary byte strings of 0 to 700 B, 400,000 with a plausible header and random tail, 200,000 well-formed questions (random names, types and classes, up to 4 questions, a quarter truncated): no panic, every answer ≤ 512 B (longest 512 B), 747,924 answered (the others are `Err` → `None`), 28,643 A records found in the replies, every one 192.168.4.1. (3) L2: the DNS loop answers nothing on esp-emu because UDP `hostfwd` cannot reach the access point (F30), so the datagram path is L3 (0.3). | API verified (source); size **measured (+1,968 B)**; no-panic **verified (L1 proptest, 10^6)**; the loop on a phone **→ 0.3** |
| F30 | The test harness reaches the firmware's HTTP over its access point through esp-emu `hostfwd` (TCP) | `tests/l2/README.md:100` | TCP over the access point: verified. UDP 53 to the access point: **not possible on esp-emu**, UDP `hostfwd` reaches only the station stack (esp-emu 1.5.0 says so at start-up). A live join beside an access-point client (same mode, no mode switch): works, the client stays (F34). **verified (L2 probe 0.1, 2026-12-17)**; the DNS answer over the air stays L1 and L3 (probe 0.2, task 4.3) |
| F31 | The `info` document goes out on each stream at most once per 5000 ms, rendered into the 2,128 B frame buffer (worst case measured 844 B) | `crates/api/src/ws.rs:77,429-490`; `m1-web-ui` D9 A11 | verified (code) |
| F32 | Size of one `SocketStorage` slot and of the `ap_dhcp` task future on the 32-bit target | **Probe 0.2 (L1, link map and `size_of` assertions on `xtensa-esp32-none-elf`, tree 233ffc6 on 8ff8635).** `size_of::<StackResources<N>>()`: 1,808 B for N = 0, 2,160 B for N = 1, 3,920 B for N = 6, so **one `SocketStorage` slot is 352 B** and the fixed part 1,808 B. The access point's stack was `StackResources<5>` = 3,568 B (3,576 B in `.bss` with the `StaticCell` flag); it is now a heap box of `StackResources<6>` = **3,920 B** (the sixth slot is the DNS socket), made at boot and written in place. `ap_dhcp` task storage (`ap_dhcp_task::POOL`, header included, in `.bss`): **1,424 B before, 1,688 B after** (+264 B: the DNS loop's socket, two boxed 512 B buffers and the second `select` arm; the 512 B buffers and the `UdpBuffers<1,512,512,1>` pool are on the heap, about 1.1 KB). **Core-0 margin over the 32 KB floor** (`_stack_start_cpu0` − `__stack_chk_guard` − 4 − 32,768): release esp32 **96 B → 2,816 B** (+2,720 B), test esp32 **768 B → 2,368 B** (+1,600 B; the test image also carries the probe's radio loop, `wifi_task::POOL` 536 B → 1,848 B, and the debug routes). The statics freed by the moved socket set (3,576 B) pay for everything that was added, so D8's "≤ 0 B net" holds with room; the heap pays 3,920 B + about 1.1 KB at boot (free heap measured on esp-emu s3, not comparable: 58,316 B after the probe's routes ran; the classic chip's free heap is L3). **Image size** against 8ff8635, same toolchain: release esp32 1,077,184 B → **1,089,984 B (+12,800 B)**, of which 3,572 B is the gzipped UI (probe.html, probe.js, the index.html line: the real UI is unchanged, 71,885 B → 75,457 B) and about 9.2 KB is the captive code (`edge-captive` 1,968 B, the DNS loop, the captive HTTP answers, the release table, `portal-done`, the counters, the heap socket set); test esp32 1,109,824 B → **1,126,576 B (+16,752 B)**, the extra 3.9 KB over release being the probe's radio loop and debug routes (not part of the shipped feature). Release headroom under the 1,172,864 B gate: 95,680 B → 82,880 B. | `firmware/esp32/src/captive.rs`, `ap_dhcp.rs`, `net.rs` on branch `probe-0-2` (never merged); `xtensa-esp32-elf-nm -S` on both ELF files | **verified (L1)**; heap on the classic chip → 0.3 / `m1-web-ui` 10.5 style L3 |
| F33 | On esp-emu a wrong password makes `connect_async` return `Failed(HandshakeTimeout)` only 20.5 s to 21.0 s after the call (20.96 s, then 20.46 s from an already connected station; `M2 MIC verification failed` lines from the emulated access point come first; an earlier run with a 20 s guard timed out at exactly 20.0 s). `ATTEMPT_TIMEOUT` is 20 s, so the guard fires first: the stored-password boot path logs `station connect timed out`, never a reason, and a D5 step 3 bound of 20 s would report `failed`, not `wrong_password`. An absent SSID returns `NoAccessPointFound` after 2.1 s | L2 probe 0.1 logs below; `wifi.rs` `ATTEMPT_TIMEOUT` | **verified (L2 probe 0.1, 2026-12-17)** on esp-emu; the delay on a real router **unverified → 0.5** |
| F34 | On esp-emu, with an access-point client associated (emulated station, one lease), a live join in `AccessPointStation` mode (the radio was already in that mode, D5 step 2) keeps the client: `set_config` `Ok`, `connect_async` `Ok` in 463 ms (a good join), `Failed` (absent SSID, wrong password), and after each outcome and a restore to the idle station `GET /api/v1/info` through the access point (Host 192.168.4.1) still answers 200 with `access_point.clients` 1 and no `AP client left` or second `AP client joined` line. Caveats: events during the connect window are the known blind spot of `wifi.rs`, and esp-emu does not appear to model the channel move (the station reports channel 1, the access point is set to 6, and the log shows no switch): the phone-side effect is L3 | L2 probe 0.1 logs below | **verified (L2 probe 0.1, 2026-12-17)** for the association; channel move **unverified → 0.5** |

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

Not answered on esp-emu, so left to L3: whether a phone's association survives the channel move (0.5), the `DisconnectReason` a real router gives and how long it takes (0.5), UDP 53 answers over the air (0.2, 0.3).

## Decisions

### D1. Wildcard DNS on the access point only
While the access point is up, its stack answers every A/IN query with 192.168.4.1 (TTL 10 s). Any other type gets NOERROR with no answer, and a malformed datagram gets no answer. Nothing listens on port 53 of the station stack. DHCP announces 192.168.4.1 as router and DNS (`ServerOptions::dns`, F1).
- **Placement.** The loop runs inside the existing `ap_dhcp` task (a `select` of the DHCP server and the DNS loop): no new task pool, no new static future slot (F17). Its UDP socket and its 512 B receive and send buffers are heap boxes made at boot.
- **Options:**
  - (a) **Wildcard, chosen.** Every vendor's probe host resolves (Samsung, Xiaomi and Huawei use their own hosts), and a typed address lands on Nova.
  - (b) Only a list of probe host names. Rejected: the list goes stale and misses vendor hosts, for no gain, since a foreign Host gets no data anyway (D3).
  - (c) No DNS, DHCP option 114 only. Rejected for v1: RFC 8908 needs an HTTPS API with a valid certificate (F24). Not blocked: option 114 is one more `ServerOptions` field once M6 brings TLS.
- **Cost.** Every app on a phone that joins now resolves to 192.168.4.1, so background HTTPS connections hit port 443 and are reset by smoltcp. Background plain-HTTP requests reach the 3 access-point connection tasks; D3 closes them at once. Probe 0.3 counts captive answers per minute with a real phone.

### D2. DNS reply code: `edge-captive`, wrapped in `api`
`api::captive::dns_reply(query, out) -> Option<usize>` calls `edge_captive::reply` (F29) with the `io` feature off. It returns `None` on any error, and it drops a query over 512 B or one whose answer would exceed 512 B.
- **Dependency line:** `no_std` and no alloc; MIT or Apache-2.0; maintained in the `edge-net` family that `edge-dhcp` and `edge-mdns` already come from; reuses the `domain` 0.12.3 parser already linked by `edge-mdns`. Expected size is a few KB, measured by probe 0.2.
- **Why in `api`:** the wrapper is host-tested with proptest on arbitrary bytes (no panic, output ≤ 512 B, A answers equal 192.168.4.1). A crate of its own was rejected: one function, one consumer.
- **Fallback if probe 0.2 finds a panic or a size above 6 KB:** a hand-written reply in the same function. It parses header and question, copies them, appends one A record with name pointer `0xC00C`, and is proptested the same way.

### D3. Captive answers on the access-point HTTP path
- **Scope.** A request through an access-point connection task (F6) gets a captive answer instead of the guard's 403 when all of these hold:
  - the method is GET or HEAD;
  - a Host is present, within the guard's bounds, and not allowed;
  - the path does not start with `/api/` or `/debug/`.
- **Everything else is unchanged:** API and debug paths, other methods, a missing Host, and the whole station side.
- **Order:** before `api::route`. The decision is a pure function `api::captive::classify(interface, method, host, path, released) -> Option<CaptiveAnswer>`, which returns `None` for the station interface.
- **Answers.** Each carries `Cache-Control: no-store` and `Connection: close` and is written from static bytes: no heap buffer, no Nova data.
  - A released client (D4) asking a probe path gets the probe answer: `/generate_204` and `/gen_204` → 204; `/hotspot-detect.html` and `/library/test/success.html` → 200 `<HTML><HEAD><TITLE>Success</TITLE></HEAD><BODY>Success</BODY></HTML>`; `/connecttest.txt` → 200 `Microsoft Connect Test`; `/ncsi.txt` → 200 `Microsoft NCSI`.
  - Otherwise a probe path gets 302 to `http://192.168.4.1/?portal`, and any other path 302 to `http://192.168.4.1/`.
- **Why the `?portal` marker:**
  - iOS and Android open their portal window on the probe URL (F20, F28), so the marker tells the UI it runs in the portal window, with no user-agent sniffing.
  - A browser where the user typed an address gets no marker.
  - The marker is a hint, not a security property: a wrong guess costs one extra screen (D7).
- **Why the guarantee of `m1-api-v1` D9 holds.** A rebinding page under a foreign name, pointed at 192.168.4.1 by our own DNS, gets a body-free redirect to another origin, or a constant probe body. Reading the redirect target is a cross-origin read, blocked by CORS, and Nova still sends no CORS headers. No route, asset, state or token is served under a foreign Host. Safety review gate 0.9.
- **Rejected:**
  - 200 with the UI under the foreign Host. That is exactly the rebinding exposure D9 forbids, and the UI would run under the wrong origin.
  - A 511 status. Clients treat it like a redirect but give it no Location to open.

### D4. Per-client release
- **Table.** At most 4 entries, one per lease address `.2`–`.5`, boxed on the heap at boot (about 8 B). An entry is set by `POST /api/v1/setup/portal-done` from that peer address (F6).
- **Clearing.** The whole table is cleared when the access point stops, and when its client count reaches 0 (`wifi::ap_clients()`).
- **Release moment.** Chosen: explicit, by the UI, when the user leaves the portal window (D7). Rejected: release at the first page load. Android closes its portal window once the network validates (F21), which would close the window in the middle of setup. The explicit route keeps the moment in the UI, so probes 0.3 and 0.4 can move it without a firmware change.
- **Keying.** Chosen: the lease address. Rejected: keying on the DHCP hardware address. That needs Nova's own receive loop in place of `io::server::run` (F2).
- **Residual (availability only).** A released phone's address is handed to a new phone in two cases: after a Release, or once its lease expired with the range used up (F3), and another client kept the count above 0 meanwhile. The new phone then gets "internet OK" and no automatic portal window, and has to type `192.168.4.1`.
- **Client count drift.** The count can drift while the `wifi` task holds the radio (connect, scan, join: the blind spot of `wifi.rs`).
  - A missed leave keeps the table: the residual above.
  - A missed join followed by a leave can bring the count to 0 with a phone still associated. The table is then cleared and that phone is redirected again: the safe direction, at worst a second "sign in" notice.

### D5. Live setup join
- **Route.** `POST /api/v1/installer/wifi-join {wifi_ssid, wifi_psk?}`.
  - **Access.** Installer session. The route exists only on access-point connection tasks; through the station it answers 404. A join through the station would cut the requester's own link.
  - **Body.** Same validation and meaning as `PUT installer/system`: an absent `wifi_psk` keeps the stored password, `""` means an open network.
  - **Hand-off.** The handler validates, then hands `(n, ssid, Secret psk)` to the `wifi` task through a depth-1 numbered mailbox boxed on the heap, the scan pattern (F13). It answers 202 `{join: n}` once the task has taken the request, and 503 `busy` at once when the task is scanning, joining or attempting (F36 of `m1-web-ui`). The 202 does not wait for the outcome: the phone may drop during the join (D6).
- **Sequence in the `wifi` task.** Each step is bounded, and the steps run one after another:
  1. Publish `join {n, joining}`. If the station is up (a second join), disconnect it (≤ 2 s).
  2. `set_config(AccessPointStation(candidate, ap))`: the same mode, so no Wi-Fi restart (F9).
  3. `connect_async`, at most `ATTEMPT_TIMEOUT` 20 s. Failure reasons map as `NoAccessPointFound` → `not_found`; `AuthenticationFailed`, `HandshakeTimeout` and `FourWayHandshakeTimeout` → `wrong_password`; timeout and anything else → `failed`. Probes 0.1 and 0.5 confirm the mapping on real routers.
  4. Wait for a station IPv4 address, polled every 250 ms, at most 15 s, else `no_address`.
  5. Store: build `SystemUpdate` from the stored record with the new SSID and password, and stage it through `installer::stage_system` under the PUT lock. Try the lock for at most 5 s. Wait for the system completion for at most 10 s. A miss or a refusal is `not_saved`.
  6. **Success:**
     - the task's station credentials become the candidate;
     - `WifiPolicy::setup_joined(now)`: SSID present, link up, access point kept until restart, restart due at `now + 300 s` (D6);
     - publish `join {n, joined}`.
  7. **Failure:**
     - disconnect if associated;
     - `set_config` back to the stored or idle station;
     - publish `join {n, failed, reason}`.
     - The policy is left as it was (the scan rule), except that a station that was up before step 1 is reported lost, so the policy reconnects it at once.
- **Outcome.** `info.network.join = {n, state, reason?} | null` (`local-api` delta). The number lets the UI ignore any outcome that is not its own join's: the HTTP answer and the stream frames travel on different connections, so their order is not guaranteed. Info is checked every 5 s at most (F31), so the UI learns the outcome up to 5 s after the join. Accepted: the join itself takes 3 to 20 s.
- **Options:**
  - (a) **Join then store, chosen.** This is owner direction 3, and only this order gives the IP before the access point stops.
  - (b) Store then join, rolling back on failure. Rejected: two writes, and a power cut between them leaves a wrong network stored.
  - (c) Keep the restart-based join. Rejected as the main path: no IP for the redirect, and a wrong password is only found 60 s later. It stays as the fallback if probe 0.5 shows that the live join breaks the phone's session beyond recovery.

### D6. After a successful join: the access point lasts until a restart, at most 300 s
- **Policy.** `WifiPolicy` gets a `keep_ap` flag. `station_connected` does not switch to station only while it is set, and the flag is cleared only by a restart. The `wifi` task calls `restart::request()` (F16) when `restart_due_ms` passes.
- **Ending the setup early.** "Open Nova on my network" sends the existing `POST /api/v1/installer/restart`. No new route.
- **Why a restart and not a radio switch to station only:**
  - a radio switch drops and re-associates the station anyway (F12), so it gains no time;
  - a restart applies every pending "at next restart" setting, notably an access-point password changed in setup. Without it, a later fallback access point in the same boot would still use the default;
  - it needs no new transition in the policy.
- **Why 300 s.** Long enough for the portal-window path:
  - close the window;
  - open the browser at 192.168.4.1;
  - log in;
  - tap the button.
  Short enough to bound the exposure: the access point, perhaps with the default password, lingers while the unit is already on the owner's network. Owner decision Q1 (2026-12-17): 300 s.
- **Residual.** A firmware upload through the access point inside those 300 s is cut by the timed restart. The OTA writes the inactive slot, so the old image runs and the upload can be retried.
- **Rejected:** a new unauthenticated "close access point" route (one more radio-control surface for no gain), and an unbounded linger.

### D7. First-run UI flow
- **Portal window** (`?portal`, D3). The welcome step offers two choices.
  - **"Continue in my browser" (primary).** It shows `http://192.168.4.1` with a copy action, posts `portal-done`, then navigates to `/?portal&released` to give the OS a page load to re-probe on. Android then closes the window (F21) and iOS shows "Done" (F28). The user opens the browser, and setup runs there with the automatic redirect at the end.
  - **"Continue here".** Setup runs in the window. The end page shows the address and the copy action, and "Open Nova on my network" (restart) closes the window when the access point stops. The user then opens the copied address.
  - **Why the browser is offered at the start, and not only at the last step (owner point 5):**
    - the installer token lives in page memory (`m1-api-v1` D11), so a switch at the end costs a second PIN entry;
    - only a real browser can follow Nova to its new address.
    - The end page still offers it.
- **Wi-Fi step.** It uses the scan as today, then `wifi-join`. It shows "Connecting…" until `info.network.join` carries its number with `joined` or `failed`, then the result:
  - `wrong_password`: the step stays, with the password asked again;
  - `not_found`, `no_address` or `not_saved`: the step stays, with the reason and "Try again";
  - `joined`: go to the end page.
  - **Phone dropped during the join (F10).** The UI reconnects (`m1-web-ui` D2) and reads the outcome from `info`. If the portal window closed and reopens, the resume rule shows the end page without a login.
- **End page:**
  - The station IPv4 address from `info.network.station`, as `http://<ip>/`, with a copy action. `http://<hostname>.local` comes second, as the name to remember.
  - "Open Nova on my network" (installer restart; login first if the page has no token).
  - **Follow.** After the restart answer, the page checks `http://<ip>/` every 2 s with `fetch(url, {mode: 'no-cors', cache: 'no-store'})`: any HTTP answer resolves an opaque response, a network error rejects. It sets `location.href` only after a resolve.
    - Local → local is not gated by Chrome LNA (F25), and a top-level navigation is not listed among the gated requests.
    - A tap on the shown link stays available in all cases.
  - After 60 s without an answer: the address, the `.local` name, and "connect this phone to <ssid>; Nova's router list shows it as <hostname>". The page keeps checking.
- **Copy.** The copy action uses `navigator.clipboard` when present, else a selected read-only field and `document.execCommand('copy')` (F26). The address always stays visible as selectable text.
- **Settings Wi-Fi section.** Through the access point it uses the same join and outcome. Through the station it keeps `PUT installer/system` and "applies at the next restart".

### D8. Memory and size (classic ESP32, 4 MB)
| Item | Budget | Basis |
|---|---|---|
| Core-0 statics | **≤ 0 B net**: the access point's `StackResources` moves from a `StaticCell` to a heap box made at boot. That frees about 5 slots of `.bss` (size F32) and pays for the new DNS socket slot (6 slots), the larger `ap_dhcp` future and any new pointer. No new task. | F17 margin 160 B (test esp32): any growth fails the link. If it still fails: `m1-firmware-integration` D14 option 1 (`MAIN_BYTES` −2 KB) |
| Heap at boot | about +4 KB: the moved socket set (about 2.5–3 KB, measured in 0.2), DNS socket plus 2 × 512 B buffers and metadata (about 1.2 KB), release table 8 B, join mailbox about 140 B (SSID 32, password 64, number, state) | F19: 97,420 B free on the classic chip in AP mode; the bar is 80 KB. The cache reserves (`CACHE_HOT_RESERVE`) do not change: no per-request buffer grows |
| Transient | join store: one `SystemUpdate` (about 300 B), as a system PUT | F14 |
| Sockets | access-point stack 5 → **6** (DNS responder). Station stack 11, unchanged. HTTP connection tasks unchanged (3 on the access point). Captive answers close their connection | F5, D3 |
| Image | about +10–16 KB release esp32: `edge-captive` (a few KB, the `domain` parser already linked), captive HTTP about 2 KB, join path and policy about 3–5 KB, routes and DTOs about 2 KB. Gate 1,172,864 B, headroom 96,560 B | F18; measured in 0.2 and 3.6 |
| UI | about +3–6 KB embedded (portal choice, join states, end page, follow, copy fallback, FR and EN strings), inside the 20,466 B spare | F18; measured in 5.6 |

### D9. How the deltas are written
- All four capabilities are in flight:
  - `network` and `http-server` (`m1-firmware-integration`; `network` also has ADDED requirements from `m1-web-ui`);
  - `local-api` (`m1-api-v1`);
  - `web-ui` (`m1-web-ui`).
- Following `m1-web-ui` D9, the new behaviour is ADDED under new requirement names, and the requirements whose text changes are MODIFIED in full:
  - `network` "Station uses the stored Wi-Fi settings" and "Provisioning access point starts when the station cannot";
  - `http-server` "Embedded UI assets carry security and cache headers";
  - `web-ui` "First run sets up the unit over the access point", "Setup resumes on a claimed unit that is not set up" and "The Wi-Fi section scans and accepts a hidden network".
- **Archive order:** after `m1-firmware-integration`, `m1-api-v1` and `m1-web-ui`. `openspec validate --strict` passes now and reports that archive needs the base specs.
- `local-api` "Cross-origin requests are refused" is not modified: it covers API routes, whose 403 stays.
- `api_version` stays at 1: the routes and the `info` field are additive (owner rule: no bump before release).

## Failure modes

Steps that act × what can go wrong. "Unchanged" means the state before the step.

| Step | Error | Power cut | Restart request | Concurrent request | Client gone or cancelled | Stale or reordered input |
|---|---|---|---|---|---|---|
| S1 DHCP ack with DNS option | Ack not sent: the client retries DHCP, and no client means no portal | Leases are in RAM; clients re-lease after boot | As power cut | `edge-dhcp` serialises in one task | Lease expires after 600 s | A forged hardware address can take the leases: accepted residual (`m1-firmware-integration` D10) |
| S2 DNS reply | Parse error: no answer, and the client times out and retries | Nothing stored | As power cut | One socket, served one datagram at a time; excess datagrams are dropped by the 1-packet buffer | Nothing held | A reply always names 192.168.4.1, so there is nothing to reorder |
| S3 Captive answer | Write error: the connection is dropped, and the OS re-probes | Nothing stored | As power cut | Each answer closes its connection, so a probe holds a task for one write only | The guard's write bound (2 s) cuts it | Released state read at answer time; a stale "released" only after an address reuse (D4 residual) |
| S4 `portal-done` | 4xx: nothing marked | Table in RAM: cleared, so the phone is redirected again (safe direction) | As power cut | Table writes are single-word stores under a critical section; two releases of one address are idempotent | Marked or not: both safe, and the UI repeats it on reload | A release from an address that left the access point stays until the AP stops or the count reaches 0 (D4) |
| S5 Join: candidate config, then connect | Refused config or a failed or timed-out connect: `failed` with a reason, stored config restored, nothing stored | Nothing stored (store is S7): after boot, setup resumes at the Wi-Fi step | Restart proceeds: nothing stored | Scan, second join or station attempt: 503 `busy` at once | The join runs to its end; the outcome stays in `info` | Outcome tagged with its number; the UI ignores other numbers (I9) |
| S6 Wait for an address | 15 s with no address: `no_address`, disconnect, restore | As S5 | As S5 | As S5 | As S5 | As S5 |
| S7 Store the system record | Lock not taken in 5 s, refused write or 10 s with no completion: `not_saved`, disconnect, restore (I8) | Record is old or new in full (F15). New: boot joins it, the AP stays down, and the phone loses the AP; the page follows if it holds the IP. Old: setup resumes | The restart service waits for the write, up to 2000 ms (F16); past that, as a power cut | Serialised with system and limits PUTs by the PUT lock; last writer wins, as for two PUTs | Unaffected (the wifi task owns it) | The stored SSID and password are the join's own, taken from the request slot, never from a later request |
| S8 Restore after a failure | Refused config: retry after `RADIO_RETRY` 5 s, as today | Nothing stored | Restart proceeds | Requests get `busy` until the restore ends | n/a | Restores the credentials loaded at boot or set by the last successful join, never the candidate |
| S9 AP kept, restart due at 300 s | `restart::request` cannot fail; the restart service bounds its waits | Boot with the stored network: AP down | An earlier restart supersedes it; the deadline is RAM | A join success resets the deadline to its own `+300 s` | n/a | The deadline is monotonic time |
| S10 Installer restart from the end page | Existing route semantics | — | Idempotent with S9 | Existing restart service | 202 written first, then restart (`m1-firmware-integration` D12) | — |
| S11 UI navigates to the new address | Address never answers: the 60 s hint, link and `.local` stay | n/a | Unit restarts again: the check continues | Each answer is a fresh check, so they do not interfere | Page closed: the user has the copied address | Navigation only after an answer from that exact address (I12). An address that now belongs to another device answers too: accepted, since the address is only seconds old and the router keeps Nova's lease across a restart (checked in 0.6) |

**Safety argument.** None of these steps sends RAPI, changes a cap or a gate, or stores anything but the `system` record. The rebinding protection loses nothing: the only new answers under a foreign Host are body-free redirects and constant probe bodies, through the access point only. An access-point client still gets user level only:
- the join and the restart need the installer session;
- `portal-done` changes only that client's probe answers.

The 300 s exposure after a join is the same exposure the setup already has (`m1-firmware-integration` D10, default password residual), bounded in time. A restart during a charge is a mandatory L2 scenario ("Nova reboot") and does not change the controller's own limits.

## Invariants

Each one has a test task.

| # | Invariant | Task |
|---|---|---|
| I1 | Through the station, a request with a non-allowed Host gets 403 and is never redirected | 1.3 [L1], 4.1 [L2] |
| I2 | Through the access point, a request with a non-allowed Host receives no byte of Nova data: its body is empty or one of the four fixed probe bodies | 1.3 [L1 proptest over method × path × host], 4.1 [L2] |
| I3 | Paths under `/api/` and `/debug/` keep the 403 for a non-allowed Host on both interfaces | 1.3 [L1], 4.1 [L2] |
| I4 | A probe gets the success answer only from a lease address released since the access point last started and since its client count was last 0 | 1.4 [L1], 4.2 [L2] |
| I5 | The DNS reply never panics and never exceeds 512 B on any input; every A/IN answer is exactly 192.168.4.1 | 1.2 [L1 proptest] |
| I6 | No DNS answer, captive answer or setup route is served through the station interface | 1.3, 1.5 [L1], 4.1, 4.3 [L2] |
| I7 | The system record changes on a join only after association and an address | 2.3 [L1], 4.3 [L2] |
| I8 | The station stays on a joined network only while that network is stored | 2.3 [L1], 4.3 [L2] |
| I9 | An outcome is never reported or shown under another join's number | 1.6 [L1], 5.3 [L1 UI] |
| I10 | A failed join leaves the policy's next attempt time unchanged; a station that was up is reconnected at once | 2.2 [L1 proptest] |
| I11 | After a successful join a restart comes at most 300 s later, and only one | 2.2 [L1], 4.4 [L2] |
| I12 | The UI navigates to the new address only after a request to it was answered | 5.4 [L1 UI, Playwright] |
| I13 | Neither the Wi-Fi password nor the access-point password appears in any response, `info` document or log line | 1.5 [L1], 4.3 [L2 console scan] |

## Risks / Trade-offs

- **Phones drop when the access point moves to the station's channel (F10)**
  → CSA is on. The UI reconnects and resumes, and the resume rule shows the end page without a login. Probe 0.5 measures the drop. If the portal window cannot come back, the fallback is the restart-based join (D5 (c)).
- **Android with mobile data keeps a real browser off the access point (F23)**
  → The release makes the Wi-Fi validated, hence the default network (F22). Probe 0.3 checks with mobile data on.
- **Background app traffic fills the 3 access-point connection tasks (D1)**
  → Captive answers close at once. Probe 0.3 counts them. If needed, a later change answers the DNS for a probe-host list only.
- **The core-0 link fails (F17)**
  → The socket set moves to the heap (D8); then D14 option 1.
- **A strict private DNS or VPN client gets no portal**
  → It types 192.168.4.1, as today. The access point's SSID is the hostname, as before.
- **Windows shows "No internet" after release** (its DNS check expects 131.107.255.255)
  → Accepted: Windows still opens the browser on the redirect, and laptops do not leave the network on their own.
- **`.local` fails on Android (F27)**
  → The IP is primary; `.local` is shown only as the name to remember.
- **Firefox before the `generate_204` endpoint**
  → Its `canonical.html` and `success.txt` probes keep getting the redirect, so Firefox shows a login bar. Accepted.

## Migration Plan

- No data migration. The `system` record format and the routes it uses are unchanged.
- `api/openapi.yaml` gains the two routes and `info.network.join`, all additive.
- Rollback: OTA to the previous image. The stored settings are read by it as before.

## Open Questions

Deferrable; none changes the specs or the task breakdown.
- **Q1 (owner) — decided 2026-12-17: 300 s.** Restart delay after a join (D6). Shorter shrinks the exposure but can cut the portal-window path.
- **Q2 (owner) — decided 2026-12-17: yes.** The browser offer comes at the start of the portal window as well as at the end (D7). This refines owner point 5.
- **Q3 (probes 0.3, 0.4).** The release moment: if iOS or Android behave other than F21 and F28 predict, the UI moves the `portal-done` call. No firmware change.
