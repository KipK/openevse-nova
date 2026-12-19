# Design: m2-mqtt-client

## Context

See proposal.md. Owner decisions of 2026-12-19, binding:
- MQTT comes before the measurement input and shedding. This change is the transport only.
- Measurement topics carry raw numeric payloads, one topic per measurement. No JSON (memory).
- The owner's source is a LiXee ZLinky on a Linky in standard mode, through zigbee2mqtt, with Home Assistant able to republish on raw-value topics. There are no solar panels: divert cannot be checked at L3 at his place, and it is not part of this change.
- Nothing received over MQTT is written to flash. The configuration is written only when its settings change.
- An OTA upload must stay admitted beside 2 event streams on a station unit (`m2-phases-energy-meter` A16).

Owner decisions of 2026-12-19, after probe 0.1:
- The client is `minimq` pinned `=0.13.6`, MQTT 5 by default, MQTT 3.1.1 supported. Home Assistant requires MQTT 5 brokers from 2027-01-01 (owner statement). D1.
- The TLS reserve is lowered from 400,000 B to 200,000 B: the `release` gate becomes 1,372,864 B. This change carries the MODIFIED `firmware-runtime` requirement and the `build.sh` gate. D2.
- TLS in M6 is TLS 1.3 only (`embedded-tls`), with CA certificates in the FS partition. Nothing is built here. D9.
- An OTA upload ends the MQTT session until the restart that follows it (D2 rule 3), so `m2-ap-heap-on-demand` is not a prerequisite. D2, D5.
- Measurement topics carry raw numbers, are source-agnostic, and cover 5 quantities including grid voltage. D4.

Verification levels: L1 host, L2 esp-emu esp32s3, L3 hardware. "Unverified" marks a claim that a probe of group 0 must settle before implementation.

## Assumptions

| # | Fact the design relies on | Evidence |
|---|---|---|
| A1 | The firmware is no_std esp-hal 1.3.0 + esp-rtos/Embassy + esp-radio, with embassy-net 0.9.1 on smoltcp 0.13.1. ESP-IDF, esp-mqtt and esp-idf-svc are not linked and are not an option. | `firmware/esp32/Cargo.toml:1-3`, `:64-87`; `firmware/esp32/Cargo.lock` (smoltcp 0.13.1); arch spec §21.4 "no_std esp-hal + Embassy is final" (owner 2026-12-16) |
| A2 | The station stack has exactly 11 socket slots: DNS, DHCP, mDNS, SNTP and 7 HTTP. embassy-net panics when a socket is added beyond them. MQTT needs one more slot. | `firmware/esp32/src/net.rs:31-37`; `m1-firmware-integration` design (archived) "MQTT (M3) adds one" |
| A3 | On the classic ESP32, `MAIN_BYTES` (the main heap) is the balancing item against the 32 KB main stack floor. The release image had 160 B over that floor. Every new static byte on esp32 therefore costs one heap byte. On esp32s3 `MAIN_BYTES` is a fixed 80 KB. | `firmware/esp32/src/heap.rs:25-47` |
| A4 | Free heap at L2, esp32s3 `test` image, station unit: 63,996 B with 2 streams; an upload needs 61,773 B (work block 5,544 + reserve 56,229). The margin is 2,223 B at rest and about 1.9 kB at admission. Three streams and an upload: a measured 503 `busy`. Probe 0.1 measured the same rows again on its base: 75,068 B idle, 63,996 B with 2 streams, "2 streams + upload" admitted (free 54,060 B while it runs) [L2]. | `m2-phases-energy-meter` A16; `tests/l2/test_stream_heap.py`; `firmware/esp32/src/ota.rs:88-97`, `:260-264`; probe log `~/.cache/nova-mqtt-probe-logs/l2-base.log` |
| A5 | HTTP buffers are refused when they would leave less than `HEAP_FLOOR_BYTES` = 32 KB free (`try_buffer`). The radio and core 1 allocate outside that admission. | `firmware/esp32/src/http.rs:301-311` |
| A6 | The shelved change `m2-ap-heap-on-demand` gives back about 6,204 B on a station-only unit: the access point's boxed socket set (3,920 B) and `DnsState` (about 2.2 KB). | `nova-wt-ap-heap` branch `m2-ap-heap-on-demand`, proposal "Why"; `firmware/esp32/src/net.rs:39-47`, `:160-173` |
| A7 | `release esp32` is 1,134,800 B on probe 0.1's base (1,134,704 B on main b1afc358, coordinator). Today's `release` gate is 1,172,864 B: the 1,572,864 B bound minus 400,000 B kept for TLS. **Owner, 2026-12-19:** the TLS reserve becomes 200,000 B, so the gate becomes 1,372,864 B and the headroom on the probe base 238,064 B [L1]. The 400,000 B reserve came from the M0 TLS measurement of about +385 KB with `mbedtls-rs` 0.4.0. **Unverified:** that `embedded-tls` (TLS 1.3 only, the M6 choice) fits in 200,000 B; M6 measures it first (D9, R2). | `firmware/esp32/build.sh:68-76`; `firmware/esp32/README.md:72`; `openspec/specs/firmware-runtime/spec.md:142-162`; probe `image-sizes.txt` (`build-base`); `plans/2026-12-08-plan-openevse-nova.md:79`; `spikes/fw-nostd/Cargo.toml:35-36`, `:65` |
| A8 | Record kinds 1–6 use the six two-of-four-bit codes 0x03, 0x05, 0x06, 0x09, 0x0A and 0x0C. The map comment says a 7th kind needs a new scheme. A damaged key byte is attributed to "every record whose code bits both hold". **Verified L1 by task 0.4 (63cbfcda, exhaustive tests in `nvs-map` `map/check.rs`):** code 0x11 keeps every damage rule of the module doc beside the six codes (two of eight bits; one flip is no code; one flipped key byte names its own record only; set-only bits in both bytes name its own record plus the codes both bytes hold; a torn item names none). A residual that already existed is now documented: two or more flips in each key byte, one of them a cleared bit, can name other records only. Limits: `check::Keys(u8)` holds at most 7 kinds (an 8th needs a wider type); an older firmware does not know 0x11, so a damaged MQTT item makes every record unreadable there (fail-safe) and an interrupted collection copying an MQTT item is not counted as copies. | `crates/nvs-map/src/map.rs:40-54`, `:181-196` |
| A9 | `MAX_RECORD_LEN` = 512 B, envelope included. The system record v1 is about 467 B at its largest: hostname 33, SSID 33, PSK 64, SNTP 65, four extra host names 261, and header and CRC. MQTT settings therefore do not fit in a system v2 record. | `crates/config/src/record.rs:22-23`; `crates/config/src/dto.rs` `SystemV1` |
| A10 | A new record kind or version is not in `ROLLBACK_SAFE`: its write waits for the image mark. Older images read unknown keys as unreadable and fail safe. No downgrade below `m2-phases-energy-meter` is supported. | `crates/config/src/formats.rs:1-35` |
| A11 | The image mark requires every record of `RecordKey::ALL` to be readable, except `Energy`. | `firmware/esp32/src/validity.rs:196-203` |
| A12 | Behind a collecting store, the Off was stored 500 ms after the store began with six keys (L2, `m2-phases-energy-meter` task 6.5); the asserted bound is 1000 ms. A seventh key adds work to a collecting store, not yet measured. | `m2-phases-energy-meter` A11; `tests/l2/test_energy_meter.py` |
| A13 | `Secret<N>` prints `<redacted>`, has no `Display` and no serde, and wipes itself on drop. The `config` spec already forbids the MQTT password in any response, event, log or diagnostic. | `crates/config/src/secret.rs`; `openspec/specs/config/spec.md` "Secrets are never readable through Nova interfaces" |
| A14 | System settings are installer-only and apply at the next restart (`restart_required`). Wi-Fi fields are refused in that PUT. | `openspec/specs/local-api/spec.md` "Installer system resource applies at restart"; `api/openapi.yaml` `/api/v1/installer/system` |
| A15 | Cross-core statics live in `shared.rs` behind esp-hal's multi-core critical section (`CS`). Core 0 runs the network, storage and HTTP. | `firmware/esp32/src/shared.rs:1-12` |
| A16 | Embassy tasks are cooperative. An `.await` on a socket that already holds data completes without yielding, so a busy receive loop can hold core 0. | embassy-executor semantics; the same reason as `http_socket.rs`'s bounded writes. Probe 0.1 used the D6 loop (8 packets, then `yield_now`) with `minimq`: a 60 s burst at about 200 msg/s delivered 12,087 of 12,087 messages with 0 errors, and 12 of 12 HTTP probes were answered during it [L2]. The RAPI gap and the Off bound under a flood are not measured yet: task 6.8 | probe `mqtt_probe.rs:526-558`, `l2-minimq.log` (`burst`) |
| A17 | The esp32 wear counters `flash_erases` (per partition) are in the state, and test images log every store (`config: store <key> begins`). | `crates/api/src/state.rs:565-606`; `firmware/esp32/src/hooks.rs:845-858` |
| A18 | `rust-mqtt` 0.6.0 (MIT OR Apache-2.0, MSRV 1.87, released 2026-09-22) is MQTT 5 only. It is async over `embedded-io-async` 0.7 (embassy-net's `TcpSocket` fits, as the M0 spike showed). It exposes `retain` on a received publish, `ConnectOptions::will` and `ConnectOptions::maximum_packet_size`. Buffers come from a `BufferProvider`: `AllocBuffer` (heap, per packet) or `BumpBuffer` (a caller slice). Its dependencies (`embedded-io-async` 0.7, `heapless` 0.9, `const_fn`, `log`) are all in the tree except `const_fn`. The M0 spike published and subscribed through it at L2. **Probe 0.1:** `release esp32` +84,384 B over the base (1,219,184 B, build `rm`; a variant with debug formatting reached 1,222,800 B and failed today's gate) [L1]; session heap 3,360 B, F2 60,636 B, retained flag delivered (`rx_retained` 1) [L2]. Rejected on flash (D1). | probe `image-sizes.txt`, `l2-rust-mqtt.log`; `~/.cargo/registry/.../rust-mqtt-0.6.0/README.md`, `src/client/event.rs:233-256`, `src/client/options/connect.rs:29`, `:110`, `:162`, `src/buffer.rs:54`, `:265`; `spikes/fw-nostd/src/mqtt.rs`, `Cargo.toml:60`; crates.io API; m0 task 4.3 [L2] |
| A19 | `minimq` 0.13.6 (MIT, MSRV 1.88, released 2026-11-20) is no_std, no-alloc and async over `embedded-io-async` 0.7 with `embassy-time` 0.5. Dependencies `num_enum`, `serde`, `thiserror` and `heapless` 0.9 are in the tree; `defmt` is a default feature, so it is taken with `default-features = false` (as the probe did). Source facts [L1, read]:<br>- `Protocol::V5` is the default; `Protocol::V3_1_1 { clean_session }` is chosen per session with `ConfigBuilder::protocol`. Under 3.1.1, will properties and a session expiry are refused at `connect()`.<br>- One backing buffer is split into `rx` (exactly one inbound packet) and a `tx` arena (`ConfigBuilder::from_buffer(buf, rx_size)`).<br>- In MQTT 5, CONNECT announces Maximum Packet Size = the `rx` length. An inbound packet larger than `rx` ends the session with `PacketTooLarge`, under either protocol.<br>- `InboundPublish::retained()` gives the retain flag of a received publish.<br>- The will is `Will::new(topic, payload, &[])?.retained()`, attached by `ConfigBuilder::will`; its topic holds at most 128 B, the client id at most 64 B.<br>- A refused CONNECT returns `PeerError::Rejected(ReasonCode)`.<br>- The client sends PINGREQ itself and ends the session when no PINGRESP comes within 5000 ms.<br>- `poll()` is cancel-safe if the transport's I/O futures are; `publish()` is not cancel-safe. `disconnect()` sends a normal DISCONNECT.<br>**Probe 0.1** (MQTT 5, Mosquitto at 10.0.2.1): connect with the retained will, 4 subscriptions (one SUBSCRIBE each), 6 publishes every 5 s; `release esp32` +28,896 B (1,163,696 B) [L1]; session heap 4,680 B, F2 59,316 B, retained flag delivered (`rx_retained` 1), burst 12,087 of 12,087 with 0 errors, will `offline` 48 s after the session was dropped [L2]. **Unverified:** MQTT 3.1.1 at L2 (task 6.3); the cancel safety of embassy-net's `TcpSocket` reads in source (the burst saw no loss, L2). | `minimq-0.13.6/src/config.rs:8-18`, `:27`, `:128-130`, `:172-175`, `:196-202`; `src/mqtt_client/session/handshake.rs:67-70`, `:140-142`; `src/mqtt_client/session/inbound.rs:239-242`; `src/mqtt_client/mod.rs:104-107`; `src/will.rs:8`, `:34-55`; `src/mqtt_client/session/state.rs:14`; `src/mqtt_client/session/drive.rs:143-150`; `src/mqtt_client/session/operations.rs:63`, `:187`; `Cargo.toml:44-46`; probe `mqtt_probe.rs:479-560`, `probe.patch` (`Cargo.toml`), `l2-minimq.log`, `image-sizes.txt` |
| A20 | `mqttrust` 1.0.0 (MIT, released 2026-09-28; repository `FactbirdHQ/mqttrust` not archived, last push 2026-11-17) is a full rewrite of the 0.x line, whose last release was 0.6.0 in 2022. It is no_std and async on Embassy, speaks MQTT 5 or 3.1.1 (one, chosen by a feature) and has optional `embedded-tls` 0.19. Its stack task does its own reconnect with backoff and serves a cloneable client through `embassy-sync` channels. Buffers are static (`State<M, TX, RX>`), with feature-flag limits (default topic 128 B, client id 64 B, 8 subscribers). Transport: its own `Transport` trait or an `embedded-nal` adapter; no embassy-net adapter is documented. It adds dependencies not in the tree (`bon`, `futures-util`, `itertools`, `embedded-nal-async`, `portable-atomic`). **Unverified:** the retain flag on a received message and a bound on inbound packets. It has a single 1.x release. | github.com/FactbirdHQ/mqttrust README (gh api, 2026-12-19); docs.rs/mqttrust/1.0.0; crates.io API |
| A21 | Mosquitto supports MQTT 5 since 1.6, and the Home Assistant Mosquitto add-on runs Mosquitto 2.x. **Unverified** on the owner's broker version; L3 task 9.1 records it. | mosquitto.org release notes (1.6, 2019); owner broker unverified |
| A22 | A server sets RETAIN = 1 only on a message sent because of a new subscription. A live message forwarded on an existing subscription carries RETAIN = 0 (MQTT 3.1.1 §3.3.1.3; MQTT 5 §3.3.1.3 with "Retain As Published" = 0, the default). | OASIS MQTT 3.1.1 and 5.0 specifications |
| A23 | A server must accept client ids of 1–23 bytes of `[0-9a-zA-Z]`, and may accept more (MQTT 3.1.1 §3.1.3.1, MQTT 5 §3.1.3.1). In MQTT 5 the server must not send a packet larger than the client's Maximum Packet Size (§3.1.2.11.4). | OASIS MQTT specifications |
| A24 | The DNS of embassy-net resolves through the servers DHCP gives. `.local` names need its `mdns` feature (smoltcp `socket-mdns`), which the firmware does not enable. Its coexistence with `edge-mdns` on port 5353 is **unverified**. | `embassy-net-0.9.1/Cargo.toml:454-456`; `smoltcp-0.13.1/src/socket/dns.rs:249-253`, `:542-608`; firmware features `firmware/esp32/Cargo.toml` (no `mdns`) |
| A25 | zigbee2mqtt can publish each attribute on its own raw topic (`advanced.output: attribute` or `attribute_and_json`; topic `<base_topic>/<device>/<attribute>`). The ZLinky in standard mode exposes `apparent_power` (SINSTS, VA), `rms_current` and `rms_current_ph_b`/`_c` (IRMS1–3, A) and `rms_voltage` (V), plus `active_power` (CCASN, a load-curve point, W, not instantaneous). Some attributes are polled, by default every 600 s (`measurement_poll_interval`). **Owner probe 0.5 (2026-12-19, L3, owner's unit, single-phase Linky in standard mode, reporting tuned by the owner):** the RMS voltage URMS1 (`rms_voltage`) updates about once a minute, enough since it barely moves; the apparent power SINST updates at most every 2 s when the value is above 100 VA, else every 30 s. The RMS current IRMS1 (`rms_current`) has the same reporting as SINST (≤ 2 s above the threshold, else 30 s). Consequence for `m2-meter-input` and shedding: both apparent power (VA, ≥ active power, so conservative) and current are fast inputs; current-based shedding can use IRMS1 directly; per-source expiry must allow ≥ 30 s at low load, and longer (minutes) for the voltage. | zigbee2mqtt.io/guide/configuration/mqtt.html; zigbee2mqtt.io/devices/ZLinky_TIC.html (fetched 2026-12-19) |
| A26 | The state already holds every published value: `status.kind`, `measurements.current_ma` and `power_w` from core 1's snapshot, and `energy.session_wh` and `total_wh` from core 0's meter. | `api/openapi.yaml` `State` (lines 3166-3260); `m2-phases-energy-meter` D10 |
| A27 | L2 reaches a broker on the host through the esp-emu gateway 10.0.2.1. The M0 spikes did so, and the addendum's chain draws a Mosquitto broker. **Confirmed by probe 0.1** for the `nova` image on esp32s3: Mosquitto on the L2 host (listener 1883 on 0.0.0.0, anonymous, no persistence), all three candidates connected [L2]. The Mosquitto version was not recorded; task 6.1 pins the image by digest. | `.local/docs/openevse-nova-emulation-testing-addendum.md` §7 and the diagram; `tests/l2/ci-run.sh:65-72`; probe `mosquitto.conf`, `l2-*.log` (`observer`) |
| A28 | Dropping an embassy-net `TcpSocket` removes it from the socket set without closing it: no FIN or RST is sent, so the broker sees the loss only by keepalive. `abort()` resets the connection at once. This is why the will came 48 s after the probe dropped its session [L2]; a power cut or chip reset looks the same to the broker. **Unverified at L2:** that an `abort()` makes Mosquitto publish the will within a few seconds (task 6.5). | `embassy-net-0.9.1/src/tcp.rs:429-431`, `:467-469`; probe `mqtt_probe.rs:118-131`, `test_mqtt_probe.py:146-152` |
| A29 | The probe's per-session heap is the free-heap drop when MQTT connects (idle, no stream): rust-mqtt 3,360 B, minimq 4,680 B, in-house 3,012 B. For minimq this is exactly TCP rx 1024 + TCP tx 1024 + `minimq` buffer 1,536 (rx 512 + tx 1024) + the boxed session future 1,096 B. The probe's own `held` counter (0, 584 and 0 B) is not a reliable figure: it subtracts two samples that other tasks move. The statics delta (`nm -S` on the esp32 ELF) was **not recorded** by the probe; task 5.1 measures it. | probe `l2-*.log` rows `off_idle`, `conn_idle`, `session` (`fut`); `mqtt_probe.rs:118-121`, `:479-520` |

## Goals / Non-Goals

**Goals**
- A transport that cannot hurt control: no RAPI, a bounded share of core 0, no heap below the floor, no flash writes from traffic.
- An interface `m2-meter-input` can consume unchanged. The value, its error and its receive time are kept, and nothing stale is introduced by the transport: no retained replays, no cell survives a settings change.
- The upload requirement kept (A4), by ending the MQTT session for each upload (D5).

**Non-Goals**
- Discovery, commands, the HA integration (M3), TLS (M6), and the meaning of measurements (`m2-meter-input`).

## Decisions

### D1. The client library (owner decision of 2026-12-19, after probe 0.1)

| Criterion | `rust-mqtt` 0.6.0 | `minimq` 0.13.6 | `mqttrust` 1.0.0 | In-house client (MQTT 3.1.1, QoS 0 only) |
|---|---|---|---|---|
| Fit with no_std and embassy-net | async `embedded-io-async`; `TcpSocket` plugs in directly; L2 in M0 and in probe 0.1 (A18) | async `embedded-io-async` + `embassy-time`; `TcpSocket` plugs in directly; L2 in probe 0.1 (A19) | own stack task and channels; `Transport` trait to write for `TcpSocket` (no embassy-net adapter documented); not tried (A20) | written for `TcpSocket`; L2 in probe 0.1 |
| Protocol | MQTT 5 only | MQTT 5 (default) and 3.1.1, per session | MQTT 5 or 3.1.1, one per build | 3.1.1, which every broker speaks |
| Retain flag on receive (needed for D4) | yes, `Publish::retain` [L2] | yes, `InboundPublish::retained()` [L2] | unverified (A20) | ours [L2] |
| Last will, bounded inbound packet | `will`, `maximum_packet_size` (A18) | `Will::retained()` + `ConfigBuilder::will`; Maximum Packet Size = `rx` length, larger ends the session (A19) | `LastWill`; bound unverified | ours; oversized packets drained, never buffered |
| Session heap (A29) | 3,360 B (per-packet `AllocBuffer`) | 4,680 B (two caller slices, no alloc inside) | not measured | 3,012 B |
| Flash, `release esp32`, probe session [L1] (the glue alone, build `gl`: +4,832 B; its kind is not labelled in the log and is taken as `release esp32` from its size) | **+84,384 B** | **+28,896 B** | not measured; likely the largest (QoS 1/2, reconnect, channels, wildcard matching) | **+8,416 B** |
| New dependencies | `rust-mqtt`, `const_fn` | `minimq` | `mqttrust` + 5 crates not in the tree | none |
| Licence (must be GPL-3 compatible) | MIT OR Apache-2.0 | MIT | MIT | ours (GPL-3) |
| Maintenance | active; 0.6.0 2026-09; 121 k downloads | active; 0.13.6 2026-11; 156 k downloads | new 1.0 line (2026-09) after 4 years without a release; active repository; one 1.x release | ours to maintain, fuzz and keep spec-conformant |
| TLS path (M6) | any `embedded-io-async` stream: `embedded-tls` or `mbedtls-rs` | same | built-in `embedded-tls` feature | same as the others |

- **Decision (owner, 2026-12-19): `minimq` pinned `=0.13.6`, `default-features = false`.** Every feature D3–D5 needs is source-verified (A19) and was exercised at L2 by probe 0.1. It costs +28,896 B with the probe glue, about +24,064 B for the library alone [L1]. It speaks MQTT 5 and 3.1.1 with no-alloc buffers, and brings one new dependency.
- **Protocol: a setting, MQTT 5 by default.** `MqttV1.protocol` selects `5` or `3.1.1` (D7); the task passes it to `ConfigBuilder::protocol`, with a clean session under 3.1.1. Home Assistant requires MQTT 5 brokers from 2027-01-01 (owner), so 3.1.1 is for older brokers only.
  - Rejected: an automatic fallback to 3.1.1 after a refused CONNECT. A 3.1.1-only broker may answer a v5 CONNECT by closing the socket, which looks like a network error. Alternating protocols would then hide real errors such as `refused_auth`, and Mosquitto, which speaks both, cannot test it at L2. A setting costs one record byte and one select in the form, and both values are testable at L2 (task 6.3).
- **Rejected: `rust-mqtt` 0.6.0** on flash: +84,384 B, about three times `minimq`, for an MQTT-5-only client.
- **Rejected: the in-house client** despite being the smallest (+8,416 B): protocol code to write, fuzz and maintain, and no MQTT 5.
- **Rejected: `mqttrust` 1.0.0.** Its own reconnect task and channel-based client duplicate D3's policy and add 5 new dependencies. Its embassy-net transport would be ours to write, its buffer limits are sized for larger uses, and its 1.x line is young. Nothing it adds is needed here.

### D2. Memory and flash budget, and the decision rule (probe 0.1)

**What probe 0.1 measured** (`esp-firmware-dev`, a throwaway branch, never merged; sources in `~/.cache/nova-mqtt-probe-logs/probe-src/`). The minimal session: connect with a last will, subscribe to 4 topics, publish 6 topics every 5 s, receive 4 topics at 1 Hz from Mosquitto at L2.
- `release esp32` image size, and its delta against main.
- Statics delta, from `xtensa-esp32-elf-nm -S` and the link map on esp32: this is heap on that chip (A3).
- At L2 on esp32s3 `test`, `/debug/stats` 6 s after each change, the `test_stream_heap.py` method:
  - free and `min_free` idle and with 2 streams, MQTT disabled, then with MQTT connected;
  - the row "2 streams + MQTT connected + an upload".
- Each candidate's heap held while connected (`M_conn`), and its peak during a 200 msg/s burst.

**Measured by probe 0.1** (2026-12-19; heap rows on esp32s3 `test` at L2, `test_stream_heap.py` method, free heap 6 s after each change; logs `~/.cache/nova-mqtt-probe-logs/`):

| Row | `rust-mqtt` | `minimq` | in-house |
|---|---|---|---|
| `release esp32` image (base 1,134,800 B) [L1] | 1,219,184 (+84,384) | 1,163,696 (+28,896) | 1,143,216 (+8,416) |
| Idle, MQTT off / 2 streams, MQTT off [L2] | 75,068 / 63,996 | 75,068 / 63,996 | 75,068 / 63,996 |
| Idle, MQTT connected [L2] | 71,708 | 70,388 | 72,056 |
| Session heap, `M_conn` (A29) [L2] | 3,360 | 4,680 | 3,012 |
| **F2**, 2 streams + MQTT connected [L2] | 60,636 | **59,316** | 60,984 |
| F2 − need (62,797) | −2,161 | −3,481 | −1,813 |
| 2 streams + MQTT connected + upload [L2] | 503 `busy` | 503 `busy` | 503 `busy` |
| 60 s burst at about 200 msg/s: delivered, errors, HTTP probes answered [L2] | 12,089 / 0 / 12 of 12 | 12,087 / 0 / 12 of 12 | 12,076 / 0 / 12 of 12 |
| Lowest free heap over the run, burst included [L2] | 54,492 | 53,172 | 54,840 |
| Retained flag on receive / will `offline` after the session drop [L2] | yes / 48 s | yes / 48 s | yes / 48 s |

The statics delta was not recorded (A29); task 5.1 measures it for `minimq`.

**Outcome.** No candidate reaches `need`. For each, `F2` + 6,204 B ≥ `need`, so rule 2 would apply (`m2-ap-heap-on-demand` first). **The owner chose rule 3 instead (2026-12-19, extending the Q4 answer):** an upload ends the MQTT session until the restart that follows it, so this change does not wait on `m2-ap-heap-on-demand`. With the session ended, the upload finds the heap of the row "2 streams, MQTT off", 63,996 B, where the upload is admitted today (A4). The yield is built for every upload, not only when admission would fail (D5): one behaviour to test, and M6's TLS session needs it anyway (D9).

**Budget for this change** (owner, 2026-12-19: the `release` gate becomes 1,372,864 B, A7).
- Flash: at most **+45,000 B** on `release esp32` for the whole change: the measured `minimq` session (+28,896 B) plus about 16 KB for the record, validation, route, session policy and UI section. On the probe base the change then ends at most at 1,179,800 B, which leaves at least 193,064 B under the gate for `m2-meter-input`, shedding, divert and M3. The 200,000 B TLS reserve lies above the gate and is not part of any budget.
- Above +45,000 B the owner decides. The fallback order of `m1-firmware-integration` still applies: UI assets in the FS partition on 4 MB boards, as the language-pack plan already points to.
- Heap: the upload requirement holds through the yield (D5); task 6.5 measures it again with the final code.

**Decision rule as written before the probe** (kept for the record). `F2` is the measured free heap at rest with 2 streams and MQTT connected; `need` is 61,773 B + 1,024 B of margin.
1. `F2 ≥ need`: proceed. No prerequisite.
2. Otherwise, if `F2` + 6,204 B (A6) `≥ need`: `m2-ap-heap-on-demand` becomes a prerequisite.
3. Otherwise: the MQTT session yields to an upload (D5). MQTT stays down until the restart that follows the update, or reconnects at once after a refused or failed upload. Measurements stop for the length of the upload, which `m2-meter-input` must treat as stale data (Q4).
4. If it still fails: smaller buffers (TCP 512/512, inbound packets 256 B), then an owner decision.

### D3. Connection lifecycle (core 0, one task)
- One Embassy task `mqtt_task(sta_stack)` on core 0. Disabled: it waits for a settings change and holds nothing but its task and the socket slot.
- **Attempt:**
  1. wait for the station link with an address;
  2. resolve the host (an IPv4 literal, or DNS A through embassy-net);
  3. take the session buffers (D5);
  4. TCP connect within 10 s;
  5. CONNECT within 10 s with the configured protocol (D1): MQTT 5 with clean start (session expiry 0) and Maximum Packet Size 512 (minimq sends its `rx` length, A19), or MQTT 3.1.1 with a clean session; keepalive 30 s, client id, user and password if set, and last will `<base>/availability` = `offline`, retained, QoS 0, without will properties (3.1.1 refuses them, A19);
  6. publish `online`, retained, to `<base>/availability`;
  7. subscribe to each configured measurement topic at QoS 0, one SUBSCRIBE per topic, as probed (A19).
- **Backoff after any failure or lost session:** 2 s, then doubled up to 60 s, with ±20 % jitter from the firmware RNG. It resets to 2 s after a session that stayed up for 60 s. A refused CONNECT (bad credentials or not authorized) goes straight to 60 s. The broker is never hammered.
- **Lost session:** the keepalive (no PINGRESP within 5000 ms of a PINGREQ, minimq's own timer, A19), a socket error, or the station link down. The socket is aborted and the buffers freed.
- **Ending a session on purpose.** The session future is always ended as a whole, never in the middle of a `publish()`, which is not cancel-safe (A19): the receive loop selects on the timer, `poll()` and the task's signals, and acts on a signal between two steps.
- **Settings change (D7):** the session ends with `disconnect()`, a normal DISCONNECT without the will, bounded at 1000 ms, then the socket is aborted. The cells are cleared and a new attempt starts at once with the stored settings.
- **Upload (D5 "yield"):** the socket is aborted (RST, A28) without DISCONNECT, so the broker publishes the will `offline` at once, and the buffers are freed. The task stays in `yielded` and makes no attempt until it is resumed (refused or failed upload: an attempt at once, backoff reset to 2 s) or the unit restarts. A settings store during the yield is applied when the task resumes, or at the restart.
- **Planned restart:** no wait and no flush. A chip reset sends no FIN (A28), so the broker publishes the will after its keepalive expires: 48 s measured at L2 against Mosquitto (1.5 × 30 s plus the broker's check period); the spec bound is 60 s. `restart.rs` is unchanged.
- **Status** (core 0 only, for the API): `disabled | waiting_network | connecting | connected | backoff | yielded`, plus the last error: `dns | tcp | timeout | refused_auth | refused | protocol | no_memory`, its time and the time connected since. `refused_auth` maps the CONNACK reason codes 0x86 and 0x87 (MQTT 5) and the return codes 4 and 5 (3.1.1); how minimq reports the 3.1.1 return codes is checked by the L1 mapping test and the L2 "Wrong password" test under 3.1.1 (tasks 3.1, 6.3).

### D4. Measurement topics and the hand-off interface
- **Quantities** (`evse_core::measurement::Quantity`, no_std): `GridPower` (W; positive = import, negative = export), `GridCurrentL1`, `GridCurrentL2` and `GridCurrentL3` (A), and `GridVoltage` (V, line to neutral; owner decision 2026-12-19: Home Assistant republishes the Linky's URMS1 on it, about once a minute, A25). The sign convention and units are documented here; enforcing them, and how a measured voltage replaces the configured nominal voltage (energy meter, `power_w`), belong to `m2-meter-input`. Solar production is left out of this change only because its consumer (divert) is a later change; a signed `GridPower` already carries export for divert, and the divert change adds a production topic with a new record version. **Source-agnostic (owner, 2026-12-19):** nothing in Nova assumes a given meter. Any source that publishes a raw number on a topic works (a meter that publishes raw topics natively, such as Shelly Gen1 `shellies/<id>/emeter/<n>/power`, Home Assistant, Node-RED, zigbee2mqtt attribute output); every topic is free text, every quantity is optional, and the owner's ZLinky only serves as the L3 example. The recipe document covers the generic case first and the ZLinky as one example.
- **Payload parser** (`evse_core::measurement::parse_raw(&[u8]) -> Result<i32, PayloadError>`), total:
  - the grammar is optional ASCII spaces, then `[+-]?digits[.digits]`, then optional ASCII spaces;
  - the value is in thousandths of the unit, with extra decimals truncated toward zero;
  - errors: `TooLong` (more than 32 bytes), `NotANumber` (covers `unavailable`, `unknown`, an empty payload, JSON, exponents, commas, NaN), `OutOfRange` (beyond `i32`).
  - No floats are used.
- **Reading:** `RawReading { value_milli: Result<i32, PayloadError>, received_at_ms: u64 }`. `received_at_ms` is the monotonic Embassy time when the PUBLISH was decoded.
- **Hand-off cell:** `shared::MQTT_READINGS: Mutex<CS, Cell<[Option<RawReading>; 5]>>`, plus a per-quantity `u32` count of readings stored. It holds the latest value only: no queue, so no backlog and no unbounded growth. Any core can read it, so the future consumer may run on core 1. The source (MQTT) is the cell itself; `m2-meter-input` adds the API cell beside it.
- **Rules (invariants, tested):**
  - **I1.** A PUBLISH with RETAIN = 1 never reaches the cell (A22). It is counted as `retained_dropped`. Measurement publishers must not depend on retained messages; the recipe says so.
  - **I2.** An unparseable payload replaces the cell's value with its error. The earlier value is never reported as the latest after it.
  - **I3.** A settings store clears every cell before the session restarts. No reading received before a settings change is reported after it.
  - **I4.** A topic that matches no slot (a broker error) is dropped and counted. Topics are matched exactly; filters with `+` or `#` are refused at validation.
  - **I5.** `received_at_ms` never decreases for a quantity.
- **Not done here:** expiry, plausibility, which source wins, and staleness of the measurement itself. A message delayed in the TCP stream carries its receive time; bounding that staleness is `m2-meter-input`'s job (risk R3).

### D5. Buffers and heap admission
- Session memory is taken from the heap when an attempt starts and freed when the session ends, as probed (A29): TCP rx and tx 1024 B each, one `minimq` buffer of 1,536 B (`rx` 512 for one inbound packet, `tx` arena 1024), and the boxed session future (1,096 B in the probe). Total 4,680 B, measured at L2. On esp32 a static byte is a heap byte anyway (A3); heap memory is at least returned while MQTT is disabled, down or yielded.
  - The `tx` arena holds one encoded packet at QoS 0: the largest is the CONNECT (about 230 B with the will, a 23-byte client id, a 32-byte user and a 64-byte password) or a SUBSCRIBE of a 64-byte topic. 1024 B is ample; it is not shrunk, because the heap budget is met by the yield, not by bytes here.
- **Admission:** the attempt takes its buffers only if `free − 4,680 ≥ HEAP_FLOOR_BYTES` (A5, the `try_buffer` rule; the constant is checked against the L2 row in task 6.5). Otherwise the status is `no_memory` and the next attempt follows the backoff. No reset, no partial session. The readings keep their receive times, so their age grows (D4).
- Inbound packets larger than 512 B: in MQTT 5 the broker must not send them (A23); under either protocol minimq ends the session with `PacketTooLarge` (A19). The task counts it as `oversized` and reconnects with the backoff.
- **Yield to an upload (owner, 2026-12-19; D2 outcome).** Every upload admission (`ota.rs`) first asks the MQTT task to yield, then waits at most 500 ms for its acknowledgement, sent once the socket is aborted and the session memory freed (or at once when no session or attempt holds memory). Then it admits or refuses as today. The task stays `yielded` until it is resumed or the unit restarts (D3).
  - A refused, failed or abandoned upload resumes MQTT at once. The resume sits in a drop guard on the upload path, so every exit that does not end in the switch to the new image resumes it; a successful switch restarts the unit, and MQTT stays down until then.
  - No acknowledgement within 500 ms: the upload gets today's 503 `busy` and MQTT is resumed.
  - Measurements stop for the length of the upload. The readings keep their receive times and the status shows `yielded`, so `m2-meter-input` sees their age grow and treats them as stale.
  - **I9.** While an upload holds its work block, no MQTT session or attempt holds heap.
  - **I10.** An upload that does not end in a restart resumes MQTT: an attempt starts within 2000 ms of the upload's end, without the backoff.

### D6. Core-0 share and logging
- The receive loop handles at most 8 PUBLISH packets, then calls `embassy_futures::yield_now()` (A16).
- The per-message work is bounded: exact topic compare against 4 strings, a 32-byte parse, and one critical section to store the cell.
- No log line per message. One line per state change, plus a counter of dropped and oversized packets in the status.
- The TCP rx window (1024 B) throttles a flooding broker by flow control. Mosquitto then drops QoS 0 messages for the slow client.
- Probe 0.1 ran this loop with `minimq` through a 60 s burst at about 200 msg/s: no message lost, no error, every HTTP probe answered [L2] (A16).
- Tested by task 6.8:
  - **I6.** A 200 msg/s flood for 5 min keeps the worst RAPI frame gap below 2000 ms, stores an Off within 1000 ms, and leaves `GET /api/v1/state` answering.

### D7. Settings and storage
- **Record `Mqtt` = 7, map code 0x11** (the two-of-eight scheme, A8, probe 0.4). The rejected alternatives:
  - a system record v2: it exceeds 512 B (A9), and a system write would rewrite the Wi-Fi password for every MQTT change;
  - the FS partition: it has no record layer.
- **`MqttV1`** (postcard), largest about 491 B with the envelope:

  | Field | Bound |
  |---|---|
  | `enabled` | bool |
  | `host` | `String<64>` |
  | `port` | u16 |
  | `protocol` | `V5` (default) or `V3_1_1`; API `"5"` or `"3.1.1"` (D1) |
  | `client_id` | `String<23>` |
  | `user` | `String<32>` |
  | `password` | `String<64>`, a `Secret<64>` in the domain type |
  | `base_topic` | `String<32>` |
  | `topics` | `[String<64>; 4]`, empty = not subscribed |

  TLS (M6) will need a flag in a v2 record and its CA in the FS partition: a CA never fits a record.
- **Absent:** disabled, port 1883, protocol MQTT 5, client id `nova-<device id>`, base topic `nova/<device id>` (the device id is the last 3 MAC bytes, as in the hostname), no warning. **Unreadable:** the same plus the warning `mqtt_config_unreadable`, until a store succeeds. `Mqtt` is excluded from `records_readable` (A11): an optional feature never blocks the image mark, and without MQTT there are no measurements, so `m2-meter-input` falls back safe.
- **Store then apply, without a restart.** A PUT is validated, staged as one job, stored, and only then applied: `mqtt_rev` is bumped and the task signalled (D3). In the writer order it sits with the other jobs: Off first, energy last (`m2-phases-energy-meter` D5). Before the mark the write would wait (A10), so a PUT is refused with 409 `image_not_confirmed` and never queued (as `m2-phases-energy-meter` D9).
- **Validation (422 `invalid_field`):**
  - `host`: 1–64 bytes, an IPv4 literal or a DNS name. `.local` names only if Q1 asks for them.
  - `port`: 1–65535.
  - `client_id`: 1–23 of `[0-9A-Za-z_-]`, or empty for the default (A23).
  - `user`: at most 32 bytes; empty means no authentication.
  - `password`: at most 64 bytes, and only with a user.
  - `base_topic`: 1–32 bytes.
  - Each measurement topic: at most 64 bytes; empty is allowed.
  - Every topic: UTF-8, no NUL, `+` or `#`, not starting with `$`, no leading or trailing `/`.
  - Measurement topics: no duplicates, none under `<base_topic>/`.
  - `enabled` true requires a host.
- **Password semantics in PUT:** the field absent keeps the stored password, a string replaces it, an empty string clears it. No response, log, console line or event carries it (A13).
- **Wear.** Only installer PUTs write: like the system record, a few writes a year. A hostile installer session can churn it, as it already can the system record (`m1-config` D6 bound). Received traffic writes nothing (**I7**, tested by task 6.6 through the wear counters, A17).
- **Factory reset:** Off, energy, installer, user, system, **MQTT**, access-point password, credentials. MQTT goes before credentials, so the claim order is unchanged.

### D8. Publication
- Topics under `<base>/`:
  - `availability` = `online`/`offline`, retained (D3);
  - `status` = `status.kind` (`unknown`, `disconnected`, `connected`, `charging`, `paused`, `disabled`, `fault`), retained;
  - `current_ma`, `power_w`, `session_wh`, `total_wh` = decimal integers, not retained.
- A null or stale value is not published. `status` then shows `unknown` when the snapshot is stale.
- Not retaining numeric values means a stale value never sits on the broker. A new subscriber waits at most 60 s.
- **Rate (I8):** a topic is published when its value changed, at most once per 5000 ms, and again 60000 ms after its last publication. Values come from the snapshot and the meter that the state renderer reads (A26), never from a JSON render. That is at most 6 topics × 1 per 5 s.
- QoS 0, no in-flight state. A failed publish ends the session (D3).
- These topics are a development contract: M3 freezes names, adds discovery and may change them (arch spec §9).

### D9. TLS, OCPP and M3 are not blocked
- **TLS:**
  - the transport is any `embedded-io-async` stream, so `embedded-tls` or `mbedtls-rs` slot in;
  - the record gains a TLS flag in v2, with the CA in the FS partition;
  - port 8883 is already a valid port.
- **TLS in M6 (owner, 2026-12-19):** TLS 1.3 only, with `embedded-tls`, and CA certificates in the FS partition. Nothing here blocks it: the session runs over `embedded-io-async`, which `embedded-tls` wraps, and the record gains its TLS fields in v2. A broker that speaks only TLS 1.2 will not be supported.
- **TLS flash:** the `release` gate of 1,372,864 B leaves 200,000 B for TLS below the 1,572,864 B bound (A7). The M0 figure of about +385 KB was `mbedtls-rs`; `embedded-tls` within 200,000 B is **unverified**, and M6 measures it first (R2).
- **TLS memory:** about 33–40 KB of heap per session (M0: 33.7 KB free at the lowest during TLS, `mbedtls-rs`). It cannot sit beside an upload and 2 streams. The yield of D5 already ends the session for every upload, so M6 reuses it unchanged.
- **M3 discovery** publishes configs of about 1–2 KB: the tx path and the packet bound grow then.
- **Commands (M3)** will go through `api::queue::Slots` and its latch, never RAPI (`m1-api-v1` design).

### D10. Where the code lives
- `evse-core::measurement`: `Quantity`, `parse_raw`, `RawReading`. Pure, and shared with `m2-meter-input`.
- `config`: `MqttSettings` (domain type, with `Secret`), `MqttV1`, validation, the job, `mqtt_rev`, factory reset. `nvs-map`: the code scheme.
- `api::mqtt`: the route handlers and the pure session policy, which has two real callers (firmware and host tests):
  - the backoff;
  - the topic → quantity dispatch, with the retain drop and the clear-on-change rule;
  - the publication scheduler.
- `firmware/esp32/src/mqtt.rs`: the task, the socket, the heap admission, the yield and `minimq`, holding no logic that L1 cannot test. `ota.rs` gains the yield request and the resume guard (D5).
- No new crate.

## Failure modes, by step

| Step | Error | Power cut | Restart request | Concurrent request | Client gone or cancelled | Stale or reordered input |
|---|---|---|---|---|---|---|
| Settings store (PUT) | Store fails: 503 `storage_error`; running settings unchanged | Old or new record (atomic) | `restart.rs` waits for no store in flight, as for any record (`m2-phases-energy-meter` A8) | A second PUT while one is staged: 503 `busy`; Off still goes first | The job completes; the result is dropped | n/a: the PUT carries the values; before the mark, 409, never queued |
| Apply (rev bump, session restart) | n/a | Nothing persisted beyond the record | Session dropped by the restart; the will is published by the broker | A change during an attempt aborts the attempt and restarts with the newest settings | n/a | All cells cleared before the new session (I3) |
| DNS, TCP, CONNECT | Backoff 2 s → 60 s; status shows the error | RAM only | Dropped | n/a | n/a | n/a |
| Heap admission | `no_memory`, backoff, no reset | n/a | n/a | An upload admitted meanwhile keeps its reserve: the attempt sees less free heap and backs off | n/a | n/a |
| Receive PUBLISH → parse → cell | Parse error stored as the latest reading (I2); oversized packet: session closed, counted | Cells are RAM: lost, empty after boot | Lost | Core-1 readers copy the cell under `CS`; the writer holds `CS` only for the store | n/a | Retained replay dropped (I1); unknown topic dropped (I4); a backlog delivers in order, and the latest wins with its receive time (R3) |
| Publish state | Failure ends the session, then backoff | n/a | No flush; the will marks offline within 60 s (48 s measured, A28) | Rate bound per topic (I8) | n/a | A stale snapshot publishes `status` `unknown` and no numbers |
| Upload yield (every upload, D5) | MQTT does not acknowledge in 500 ms: the upload gets today's 503 `busy`, MQTT is resumed | RAM only: the boot starts MQTT as usual; the broker publishes the will (abort, or keepalive at the latest) | A successful switch restarts the unit; MQTT stays down until then (I9) | One upload at a time (existing); a settings PUT during the yield is stored and applied on resume or at the restart | Upload refused, failed or abandoned: the drop guard resumes MQTT at once (I10) | Readings keep their receive times and the status shows `yielded`: their age grows, so `m2-meter-input` sees them stale |
| Factory reset | Erase step retried like the others | Order keeps claim safety: MQTT is erased before credentials | Restart follows the reset | A PUT during a reset: 503 `busy` (existing latch) | n/a | n/a |
| Broker flood | n/a | n/a | n/a | 8 packets per turn, then yield; TCP flow control (I6) | n/a | n/a |

Why it is safe:
- No step sends RAPI or changes a cap or a gate.
- The only write is the installer's own record.
- Every lost or wrong input either never reaches the cell (I1, I4) or reaches it with an error or a receive time (I2, I5). `m2-meter-input` turns those into expiry; until it exists, nothing reads the cell.

## Risks / Trade-offs
- **R1. Heap.** Measured: with 2 streams and `minimq` connected, 59,316 B free, 3,481 B short of `need` (D2). Resolved by the yield (D5, owner): the upload always finds the session gone. The cost is a gap in measurements during each upload, and `availability` `offline` for its length; `m2-meter-input` must treat the gap as stale data. If the final code holds more heap than the probe (task 6.5), the 3-streams row is still a 503 `busy` and nothing else changes.
- **R2. Flash.** The gate moves to 1,372,864 B (owner, A7): 238,064 B of headroom on the probe base, at most 45,000 B of it for this change (D2), at least 193,064 B left for the rest of M2 and M3. The price is a TLS reserve of 200,000 B: if `embedded-tls` does not fit in it (unverified, M6 measures it first), M6 falls back to the existing order (UI in the FS partition on 4 MB boards, then an owner decision).
- **R3. Receive time is not measurement time.** A Wi-Fi stall delays messages in TCP; the cell keeps only the newest. `m2-meter-input` must bound source staleness (for example, against the source's expected period). This is documented in the interface.
- **R4. ZLinky update rate.** Some attributes are polled every 600 s by default (A25). Too slow for shedding unless reported; owner probe 0.5 measures it. It does not block this change.
- **R5. Protocol.** MQTT 5 by default; a 3.1.1-only broker needs the installer to select 3.1.1 (D1), with no automatic fallback. Under 3.1.1 the broker is not told the 512 B packet bound, so a larger message ends the session (D5) instead of being withheld by the broker. The owner's HA Mosquitto speaks MQTT 5 (A21); L3 9.1 confirms.
- **R6. Seventh record key.** It costs more work per collecting store; the Off bound is measured again (task 6.9).

## Migration Plan
- The record is absent on every unit: MQTT disabled, no warning. Nothing to migrate.
- `nova-nvs provision` gains `--mqtt-host`, `--mqtt-port`, `--mqtt-user`, `--mqtt-topic <quantity>=<topic>` and `--mqtt-enabled`. The password comes only on stdin through `--secrets -`.
- No downgrade below `m2-phases-energy-meter` is supported; an older image reads key 7 as an unknown key (A10).

## Owner recipe: ZLinky to raw topics (task 8.1 publishes it)
- **A. Home Assistant automation (recommended).** It republishes only the values Nova needs. It can later compute a signed grid power (import − export) when production exists.
  - Trigger: a state change of `sensor.<zlinky>_rms_current` (and `_ph_b`, `_ph_c` on three-phase) and of `sensor.<zlinky>_apparent_power`.
  - Action: `mqtt.publish`, topic `nova/meter/grid_current_l1` (and so on), payload `{{ trigger.to_state.state }}`, `retain: false`.
  - The configured Nova topics: `nova/meter/grid_power`, `nova/meter/grid_current_l1`, `_l2` and `_l3`, and `nova/meter/grid_voltage` (from the Linky's URMS1).
  - Apparent power (VA) stands in for W on a Linky without production. `m2-meter-input` decides how to use it.
- **B. zigbee2mqtt attribute output.**
  - `advanced.output: attribute_and_json` keeps the HA integration working and adds `zigbee2mqtt/<ZLinky name>/rms_current` and the other attributes as raw values.
  - It applies to every z2m device and doubles z2m's MQTT traffic. `output: attribute` alone breaks z2m's HA entities.
- **Either way:** do not retain measurement messages, because Nova drops retained replays (I1). Check the update period of each topic (A25).

## Open Questions (owner)
- **Q1.** Is your broker (the HA Mosquitto) reachable by a fixed IP or a DNS name from your router, or only as `homeassistant.local`? If only `.local`, probe 0.3 adds mDNS resolution (flash cost to measure).
  - *Owner (2026-12-19):* IP or DNS name. Probe 0.3 is not needed; `.local` stays out of v1 (Nova has an `edge-mdns` responder, not a resolver).
- **Q2.** Recipe A (HA automation, recommended) or B (zigbee2mqtt `attribute_and_json`)?
  - *Owner (2026-12-19):* recipe A (HA automation).
- **Q3.** Is your Linky single-phase or three-phase? It sets which topics L3 group 9 fills.
  - *Owner (2026-12-19):* single-phase. The ZLinky reporting is configured by the owner for well-refreshed values (informs A25 and probe 0.5).
- **Q4.** If probe 0.1 shows MQTT cannot fit beside an upload and 2 streams even with `m2-ap-heap-on-demand`, do you accept that an upload closes the MQTT session (measurements stop until the restart that follows)? (D2 rule 3.)
  - *Owner (2026-12-19):* yes, accepted if D2 rule 3 is reached.
  - *Owner (2026-12-19, after probe 0.1):* probe 0.1 landed on rule 2 (D2 outcome), and the owner chose rule 3 anyway: every upload ends the MQTT session until the restart, so `m2-ap-heap-on-demand` is not a prerequisite of this change.
