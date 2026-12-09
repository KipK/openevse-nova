# Design

## Context

- See proposal.md (Why). Requirements: `specs/debug-console/spec.md`.
- What exists (m1-firmware-integration, code at the time of writing):
  - `firmware/esp32/src/logger.rs`: a `log` backend that formats each record (≤ 320 B, `"{ms} {level} {target}: {args}"`) on the caller's stack, on either core, and pushes it whole into a 4096 B `Pipe` under one `critical_section::with`; a core-0 `log_drain` task writes the pipe to UART2/GPIO16. A full pipe drops the record's tail, never blocks. The `emu` image writes straight to UART0 instead. Level `Info` in every image (`main.rs` l.97).
  - `firmware/esp32/src/rapi_link.rs`: every TX frame and every RX wire line (junk and async lines included) is logged as `rapi: <ms> TX|RX <escaped>` at `Info` (`log_raw`), the format `tests/golden/log2rapi.py` reads. The RAPI traffic is already a log stream; only its transport is missing.
  - `crates/rapi`: `Command` has no raw-string variant; forbidden commands have no representation except `SetFeature`, refused at encode time; installer-only commands need an `InstallerGrant` (m1-api-v1 D13). The link owns every exchange, one in flight, reply timeout 2000 ms, `failures_for_down` 3, polls `$GG` 1 s, `$GS` 5 s, `$GU` 10 s, `$GP` 30 s, heartbeat 30 s with a pulse every 10 s (`link/config.rs`).
  - Link reconcile rules (`crates/rapi/src/link/reconcile.rs` header): capacity observed **above** the target (`$AT` field 3, `$GC`, `$GE`) is always corrected, at most once per 1000 ms per value; capacity **below** the target is not chased; `$FS` is re-sent (≤ 1/1000 ms) when the controller is seen active after Nova's last `$FS`/`$FE` reply under a pause target; the link **never resumes on its own** and never sends anything to a disabled (0xFF) or faulted controller (`untouchable`).
  - `crates/api`: installer sessions (`Bearer`, RAM, ≤ 2, idle 600 s, absolute 3600 s); guard (Host, Origin, JSON content type, size bounds); user level open on the LAN (m1-api-v1 D10); `ws::Hub` with ≤ 3 WS clients in total; m1-api-v1 D7 "Rejected: commands over WS"; the factory-reset latch (`Slots::is_latched`) that every non-`Slots` source must honour (m1-api-v1 D6).
  - m1-firmware-integration D13 planned `GET /debug/log` over an 8 KB ring in `test-hooks` images only (task 5.2, not done). Budgets (its D14): no-TLS image ≤ 1,074,560 B (images ≈ 670 KB, owner figure), free heap ≥ 80 KB.
- Upstream (audit §1): production 4 MB builds define `ENABLE_FULL_RAPI`, so the raw console `/r` and MQTT `rapi/in/#` bypass installer protection. Nova must not reproduce this (AGENTS.md: no raw RAPI passthrough).
- **Controller command catalogue** (v9 source `open_evse/firmware/open_evse/rapi_proc.cpp`, read 2026-12-09/10; v8.2 unverified, task 1.2):
  - `$G0 $G3 $G4 $G5 $GA $GC $GD $GE $GF $GG $GH $GI $GM $GO $GP $GR $GS $GT $GU $GV $GY $GZ`: each formats a reply, no argument, no side effect (l.662–896).
  - `$F1` button short press (BTN_MENU only, l.284), `$FB` LCD backlight colour (volatile, l.291), `$FC` reset fault counters and total energy, `$FD` disable (l.304), `$FE` enable (l.308), `$FF` features (EEPROM), `$FO` **panic temperature** threshold (l.375, despite its "print to LCD" comment), `$FP` LCD print (volatile), `$FR` reboot (no reply, `$AB` follows), `$FS` sleep.
  - `$S0` LCD type (EEPROM), `$S1` RTC, `$S2` ammeter calibration mode, `$S3` time limit, `$S4` auth lock, `$S5` Mennekes lock, `$SA` ammeter scale/offset (EEPROM), `$SB` boot lock release, `$SC` current (`V` volatile, none = EEPROM, `M` hardware max), `$SH` charge limit, `$SK` total kWh (EEPROM), `$SL` service level (EEPROM, changes the current range), `$SM` voltmeter calibration (EEPROM), `$SR` relay enable flags (EEPROM), `$ST` delay timer (EEPROM), `$SV` voltage, `$SY` heartbeat; `$T*` test commands; `$Z0`.
  - J1772 states C 0x03 (charging) and D 0x04 (vent required); vflag 0x0040 `ECVF_CHARGING_ON` = relay closed (`J1772EvseController.h` l.28–29, l.108). The OpenEVSE_Emulator's vflags collide (rapi-protocol skill), so the relay flag is checked at L1 and L3, not L2.
  - OpenEVSE_Emulator implements `$FR` and `$FD` (`src/emulator/rapi.py` l.67–69); whether its `$FR` emits `$AB` is unverified (task 5.2).

## Goals / Non-Goals

**Goals:** see Nova's log and the controller traffic on any unit over the LAN without a serial adapter; let an installer or agent probe the controller with reads and a bounded set of state commands during tests; keep forbidden commands unrepresentable on the console path; never exceed the installer maximum; never delay control by more than one link exchange; never block core 1 on a reader; show what Nova does after a console command; cost little flash and RAM.

**Non-Goals:** persistent controller settings from the console (`InstallerCommand` tools are a separate change); push streaming; persistent logs; run-time log levels; a serial CLI (D8); RAPI over MQTT.

## Decisions

### D1. What the console may send: one typed `ConsoleCommand` (owner decision 2026-12-10, Q2; safety-relevant)

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| A. Reads only (first draft) | smallest | none on the controller | — (superseded by the owner decision) |
| **B. Reads plus bounded sets, each a typed variant with its own guard (chosen, owner decision 2026-12-10)** | `ConsoleCommand` ≈ 250 lines in `rapi`, state checks in the link (D5) | transient effects Nova then restores, or does not (D6 matrix); residuals listed in D6 | nothing: a new variant is one reviewed addition |
| C. Upstream style: raw line with a deny-list | small | one missed spelling reaches the controller; forbidden by AGENTS.md | — |

`rapi::ConsoleCommand`, separate from `Command` and `InstallerCommand`, with no conversion into either:

| Variant | Wire | Guard (D5) |
|---|---|---|
| `Read(ConsoleRead)` | one of the 22 `$G` codes, no argument | none |
| `SetCurrentVolatile(a)` | `$SC a V` | 6 ≤ a ≤ installer maximum in force (A, rounded down), else `above_installer_max`; reset latch |
| `Sleep`, `Enable`, `Disable` | `$FS`, `$FE`, `$FD` | not in a fault state (`fault`); ≥ 60 s since the last console run-state command (`too_soon`); `Enable` needs an installer maximum ≥ 6000 mA (`above_installer_max`); reset latch |
| `Restart` | `$FR` | not charging (`charging`), not in a fault state, ≥ 60 s spacing, reset latch (owner decision 2026-12-10, Q3) |
| `LcdPrint { x, y, text }` | `$FP x y text` | the `Command::LcdPrint` text check |
| `LcdBacklight(c)` | `$FB c`, 0..=7 | none |

- **`V` is required, never forced.** `$SC 16` without `V` is the persistent EEPROM write (an `InstallerCommand`): refused as `forbidden`, with the hint "volatile only: `$SC 16 V`". Forcing `V` silently would send something other than what was typed.
- Encoding reuses `Command::write_body` for `$SC n V`, `$FS`, `$FE`, `$FD` and `$FP` (one source for argument checks); `$FR`, `$FB` and the reads have their own arms. The link encodes at send time with its own sequence id and checksum; the link's console entry takes a `ConsoleCommand`, never bytes or a `Frame`, and the firmware writes only frames from `Link::poll_transmit`. So forbidden commands cannot be expressed: the type has no variant for them, whatever the parser does.
- `ConsoleCommand::parse(&[u8]) -> Result<ConsoleCommand, ConsoleRefusal>` is total: optional spaces around tokens collapse to single spaces, optional `$`, case-insensitive command letters, ≤ 32 bytes, printable ASCII; `:`, `^` or `*` anywhere is `invalid` (no caller-supplied sequence id or checksum). Parse-level refusal classes (they only choose the message):

| Reason | Commands | Why |
|---|---|---|
| `forbidden` | `$SC n` (no `V`), `$SC n M`, `$FF D F G R T V O Z P L 0`, `$FF E`, `$Z0`, bare `$SK`, `$FC`, `$SY 165`, `$FO` (panic temperature), `$SA`, `$S2` (ammeter calibration: the overcurrent check uses the ammeter), `$SL` (changes the controller's current range), `$SR` (relay configuration) | weaken a controller safety check or limit, or write the controller's hardware or EEPROM limits |
| `managed` | `$SY` (any form), `$SV`, `$SB`, `$FF B`, `$FF <letter> 1`, `$F1` | the link owns them: `$SY` is the comms-loss fallback (a console `$SY i a` would change the per-boot heartbeat the link verified and could set a fallback above 6 A, which silently disables comms-loss protection; owner lean, agreed); `$SV` is the lost-reboot voltage reference and the energy basis; `$SB` is sent last in resync; `$FF` goes through the link's read-before-write feature path; `$F1` presses the button Nova took over (`$FF B 0`) |
| `unmanaged` | `$S0`, `$S1`, `$S3`, `$S4`, `$S5`, `$SH`, `$SK n`, `$SM`, `$ST` | persist something Nova does not manage, or make the controller stop or start on its own (time and charge limits, auth lock, delay timer), which the link never undoes (it never resumes on its own) |
| `unsupported` | anything else (`$T*`, unknown codes) | — |
| `invalid` | empty, > 32 B, non-printable, `: ^ *`, wrong argument count or range | — |

  No persistent set is allowed. The harmless persistent ones (`$S0` LCD type, `$S1` RTC) are refused too: nothing in M1 needs them, and "no EEPROM write from the console" is a simpler rule to review than a list of harmless ones.

### D2. Transport: HTTP polling with a cursor over one shared ring (kept after Q4)

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A. `GET /api/v1/console?after&boot`, client polls (UI 1 s) (chosen)** | one route, cursor logic in `api` (host-tested) | latency ≤ the poll period; ≈ 1 request/s per open console | nothing; push can reuse the ring |
| B. WebSocket `/api/v1/console`, user level | a WS session kind; no auth problem now that reads are open (Q4) | takes one of the 3 WS slots shared with the UI and HA event streams: two open consoles could lock HA out of events (503 `too_many_clients`) | — |
| C. New message type on `/api/v1/events` | small | every event client pays for log traffic; its per-client queue of 8 messages cannot carry log bursts | — |

- With reads open (Q4), a WebSocket no longer needs a token path, but the 3-slot limit is the deciding cost: the console is a debug view and must not compete with the UI and Home Assistant for event streams. Polling holds no connection, so the `http-server` budget ("≥ 4 HTTP connections beside ≤ 3 WS") and m1-firmware-integration task 5.10 are unchanged; any number of LAN readers is bounded by the HTTP connection count. A reader that stops holds nothing; the 2 s write timeout bounds one answer.
- Commands stay a separate installer `POST` (m1-api-v1 D7 "Rejected: commands over WS").

### D3. The ring

- `api::console::LogRing<const N: usize>`: a byte ring of whole lines (`\n`-terminated; the logger's `\r\n` stored as `\n`), a `u32` count of bytes ever written (`head`) and the offset of the oldest whole line (`tail`). A line that does not fit advances `tail` past whole lines (drop-oldest); a line longer than `N` is cut to `N - 1` bytes plus `\n`. Pure, `no_std`, no allocation, L1-tested against a `Vec` model.
- **Cursor:** a read with `after = c` and the current `boot` returns lines from `max(c, tail)`; `dropped = tail - c` when `c < tail`; `c > head` or another `boot` is a restart (`restarted: true`, from `tail`). `head` wraps after 4 GiB (≈ 200 days at 250 B/s): a cursor outside `[tail, head]` reads as a restart, an accepted glitch.
- **Boot identifier:** 32 bits from the TRNG, drawn once when the HTTP server starts (after the radio, m1-firmware-integration D13). It only tells boots apart; not a secret.
- **Writer:** `logger.rs` writes each formatted record into the ring inside the critical section it already takes, in every image kind (`emu` included). One copy of ≤ 322 B; no wait, no allocation.
- **Reader:** the route copies at most 2048 B of whole lines into a static 2 KiB buffer in chunks of ≤ 256 B, **one critical section per chunk** (≈ 2–3 µs each, estimated), re-checking after each chunk that the start is still at or after `tail`; if the writer overtook it, the copy restarts from the new `tail` and counts the loss. Reads are open on the LAN (Q4), so the global critical section is never held for a whole 2 KiB copy. The buffer sits behind a core-0 async mutex; concurrent reads take turns. JSON is rendered from the copy with no lock held; `more: true` asks the client to read again at once.
- **Size `N = 4096`.** About 1.3 link exchanges/s at the default polls, each a TX, an RX and often an `$AT` line of ≈ 55 B, plus log lines → ≈ 250 B/s, so 4 KiB holds ≈ 15 s: enough for a 1 s poller and a short replay on connect. Same size in every image; it replaces the 8 KB `test-hooks` ring (`GET /debug/log` reads this one). L2 checks that need the whole boot read the esp-emu console.

### D4. Access and the `rapi_console` toggle

- **Reading: user level, open on the LAN (owner decision 2026-12-10, Q4),** as upstream's console. `GET /api/v1/console`, behind the API guard (Host, Origin) like every user-level route; no `Authorization` needed. Consequence: the secret-freedom rule becomes a hard requirement (D7). With an unauthenticated internet-facing reverse proxy (m1-api-v1 D9 residual), the log is readable from the internet; the UI help says so, as it does for user level.
- **Commands: installer session only, and only while `rapi_console` is on.**
- **`rapi_console`: a runtime-only installer toggle (owner decision 2026-12-10, Q1).** A RAM flag on core 0, set with an installer session by `PUT /api/v1/installer/console {rapi_console}` (API and UI). Never stored in `nvs`, so no config record, no `m1-config` schema change and no factory-reset entry; off after any restart, whatever the cause (power cycle, requested restart, panic, watchdog, OTA).
  - **Timeout on top: not recommended, not added.** The toggle grants nothing without a live installer session, which already expires (idle 600 s, absolute 3600 s); the commands it unlocks are bounded (installer maximum, 60 s spacing of run-state commands, one exchange per second); a timeout would cut bench and L2 sessions. A PIN change or factory reset revokes the sessions, so the toggle is inert until a new login.
- Routes:
  - `GET /api/v1/console?after=<u32>&boot=<8 hex>` (user) → 200 `{boot, from, next, dropped, restarted, more, rapi_console, text}`. Parameters optional; malformed → 400 `invalid_field`. Path at most 46 B.
  - `PUT /api/v1/installer/console {rapi_console: bool}` (installer) → 200 `{rapi_console}`.
  - `POST /api/v1/installer/console/rapi {command: string ≤ 32 B}` (installer) → 200 `{id, command, outcome, reply, effect}`: `command` canonical (`$SC 16 V`), `outcome` `ok | refused | unconfirmed | link_lost | expired`, `reply` the reply tokens without sequence id and checksum (≤ 48 B), `effect` what Nova does next (D6). Errors: 401; 409 `console_disabled`; 422 `command_refused {reason, hint?}` (reasons of D1 and D5); 409 `link_not_ready`; 503 `busy` (another console command pending, or the factory-reset latch for a set); 504 `outcome_unknown` if core 1 answers nothing within 6000 ms (the command may or may not have been sent).
  - Check order: guard, session, body, toggle, parse (core 0), then core 1 (D5: link readiness, state guards, latch). Every refusal logs one console line (D7) and sends nothing.

### D5. Command path and link scheduling (safety path)

- **Core 0 → core 1:** `CONSOLE_REQ: Channel<CS, (u16 id, ConsoleCommand), 1>` (0 → 1; full → 503 `busy`; then `CORE1_WAKE`) and `CONSOLE_DONE: Signal<CS, (u16 id, ConsoleOutcome)>` (1 → 0, latest wins), two new rows of the m1-firmware-integration D3 table. The handler waits ≤ 6000 ms and ignores an outcome that is not its own; a client that goes away changes nothing on core 1 (the outcome is still logged).
- **Control turn (m1-firmware-integration D4):** a step after step 3 takes `CONSOLE_REQ` and calls `charger.console_submit(now, id, cmd, SLOTS.is_latched())`; after every `handle_bytes`/`handle_tick` it takes `charger.take_console_outcome()` and signals `CONSOLE_DONE`. Copies only; nothing awaits.
- **Guards, decided on core 1 at submit** from the freshest state (they come back as 422 `command_refused` or 503 `busy` through `CONSOLE_DONE`): `link_not_ready` unless `Synced`; a set while the reset latch is held → `busy` (m1-api-v1 D6: every non-`Slots` source refuses while latched); `above_installer_max` against the `Charger`'s installer maximum in force (the value `set_installer_max` applied, the same one the resolver uses, so a concurrent installer PUT cannot race it); `fault` when the latest state is 0x04..=0x11 (never clear a fault by RAPI, rapi-protocol skill; the link's own `untouchable` rule); `too_soon` for `$FS $FE $FD $FR` within 60 s of the previous console run-state command; `charging` for `$FR` when the latest state reading is C or D, or its vflags show the relay closed (0x0040). A state reading older than `status_ms + reply_timeout_ms` is refreshed with a `$GS` first, as the link already does before its own `$FS`; `$FR` is judged after that read.
- **Link:** `Link::submit_console(now, id, cmd)` stores at most one pending console command. `poll_transmit` chooses it **last**: only while `Synced`, only when no resync step, reconcile frame, pulse, poll or feature step is due, and only when `now ≥ last_console_end + 1000 ms`. One attempt, matched by sequence id like any reply. Outcomes: `$OK` → `ok`, `$NK` with seq → `refused`, timeout or bare `$NK` → `unconfirmed`, `$AB` or link down first → `link_lost`, not sent within 3000 ms → `expired`. `$FR`: no reply is expected; an `$AB` within the reply timeout is its `ok`, silence is `unconfirmed`, and neither counts toward `failures_for_down`. Any other console timeout counts like any attempt (same line, real evidence).
- **Invisible to the link's bookkeeping:** a console exchange never updates the target, the run-command level (`RunCommand`), the snapshot (a console reply is not parsed into it) or the feature state. The link sees its effect only through the controller state that `$AT`, `$GS` and `$GC` then report, so its reconcile rules apply unchanged (D6). The link's own decisions still never emit `$FD` (m1-charge-control and m1-rapi-link-and-constraints `rapi-link` scenarios): `$FD` exists only as a console command.
- **`$FR` path:** the controller reboots and sends `$AB`; the link runs its controller-reboot handling (m1-rapi-link-and-constraints D8: re-send the target in force at once, resync `$GV $GY ($SY) $SV $GE $GC $GS`, `$SB` last, so the boot lock keeps current off until Nova's limits are in place). Nothing new on that path.
- **Starvation bound:** link work always wins when due, and a console exchange starts ≥ 1000 ms after the previous one ended, so the console uses at most one exchange per second. A due link frame waits for at most one console exchange in flight: ≈ 35 ms typical (bench round trip, m1-firmware-integration Owner answers QC), the 2000 ms reply timeout at worst, when the controller is blocked and would delay the link's own frames anyway. Heartbeat: a pulse every 10 s against 30 s absorbs it. A user limit decrease waits behind at most one console exchange, the bound of a poll in flight.

### D6. What Nova does after a console set, and the notice (safety analysis)

Each accepted set returns an `effect` and logs a notice line before its frame (`console: #<id> note: …`). When the link then sends a frame that undoes it, the firmware logs `console: #<id> re-applied by Nova` right before that TX line: the link tags the first reconcile frame (current correction or `$FS` re-send) sent within 10 s after a console set's reply.

| Console command | Nova's target | What Nova does | `effect` | Bound / residual |
|---|---|---|---|---|
| `$SC a V`, a > target | run | lowers it back: `$AT` field 3 shows the capacity, corrective `$SC` at once (≤ 1 per 1000 ms per value) | `restored` | ≈ one exchange plus ≤ 1000 ms above the user, schedule or energy caps, never above the installer maximum or the controller's own maximum. Residual R1 |
| `$SC a V`, a ≤ target | run | keeps it: the link never chases below the target; restored on the next target change, controller maximum change, state change or resync | `kept` | lower current only (safe direction) |
| `$SC a V` | pause | the controller does not charge; Nova's next run target re-sends its value | `kept` | none |
| `$FS` | run | keeps the controller asleep (the link never resumes on its own); the user's Resume, or the core's next wake decision, restores | `kept` | no current (safe direction) |
| `$FE` | pause, Off, gate closed | pauses again: `$FS` re-sent ≤ 1000 ms after the active state is seen | `restored` | the relay may close for ≈ 1–2 s at ≤ the capacity Nova last set (≤ every cap at that time). Residual R2 |
| `$FE` | run, controller asleep (found asleep at boot, own sleep, button) | keeps it running | `kept` | skips the 60 s dwell and the core's resume decision. Residual R3, accepted by the owner (installer-only, runtime-only) |
| `$FD` | any | nothing: the link never touches a disabled controller; user commands answer `controller_disabled` | `not_undone` | no current (safe direction); recovery: console `$FE` or `$FR`, or a controller power cycle. Residual R4 |
| `$FR` | any | the `$AB` path of D5 | `restored` | boot lock until Nova's limits are in place |
| `$FP`, `$FB` | — | nothing; the controller's display updates overwrite them | `none` | harmless |
| reads | — | nothing | `none` | — |

- **No console set leaves the controller in a state Nova does not restore and that carries more current than Nova allows.** The only states Nova does not undo are lower current (`$SC` below target), asleep (`$FS`) and disabled (`$FD`), all safe direction, each with a visible state and a recovery path; and the run state after `$FE` on a run target, which Nova allows anyway. Persistent effects: none (D1 refuses every EEPROM write).
- **Residuals** (installer session and runtime toggle required; for `safety-reviewer`): R1 up to ≈ 1–2 s of current between the effective cap and the installer maximum; R2 one relay close of ≈ 1–2 s against a pause, Off or closed gate (gates and caps are otherwise intact, and the 60 s spacing bounds console-driven relay cycles to one per minute, the same rate as the dwell); R3 the 60 s dwell and the core's resume decision skipped once per minute at most; R4 a controller left disabled until an installer recovers it. A closed gate for "not commissioned" (installer maximum 0) refuses `$SC` and `$FE` outright (`above_installer_max`).
- **Heartbeat:** untouched. `$SY` is `managed`; no console command changes the interval, the fallback or the pulses; pulses keep running through every console command (D5 bound).

### D7. Traceability and secrets (hard requirement after Q4)

- Lines written by the console path (target `console`): on core 0 `console: #<id> installer <canonical> queued` or `console: #<id> installer refused <reason> <shown>`, where `<shown>` is the canonical form when the input parsed as a known command (even refused), else only its first token when it matches `$?[A-Z][A-Z0-9]`, else nothing: arbitrary text an installer types never reaches the open log (a PIN typed into the wrong box stays private). On core 1: `console: #<id> note: <effect>`, then `console: #<id> sent seq <SS>` just before the usual `rapi: … TX` line, then `console: #<id> <outcome>`, and later `console: #<id> re-applied by Nova` (D6). A TX line without a preceding `console: … sent` line is the link's own. The peer IPv4 is added to the `queued`/`refused` line if the picoserve binding exposes it (unverified).
- **Never in the ring:** installer PIN (first claim, login, change, factory-reset confirmation), session tokens or any part of them, any request body or `Authorization` header, Wi-Fi passphrase, AP password. Session identifiers are the tokens themselves (m1-api-v1 D11), and the claim secret is the first PIN, so both are covered.
- **Shown, not secret** (listed by the owner's request): Wi-Fi SSID and BSSID (`wifi.rs` logs the connected station info; broadcast over the air anyway), MAC-based device id (already in `GET /info`), IPv4 addresses (`net.rs`), hostname and DHCP domain, controller firmware and RAPI versions, the controller MCU id (`$GI` reply), RAPI values (current, state, energy, temperatures). Today's call sites (`firmware/esp32/src/*.rs`, read 2026-12-09) print nothing else: `storage.rs` logs record keys and boot status, never values.
- **Defences:** (1) types: `config::Secret`, `config::PinRecord`, `SystemConfig`, `api::session::Token`, `Sessions`, `route::Request`, `SystemUpdate` have redacting `Debug` and no `Display`; (2) an L1 test formats each with known secret bytes and finds none; (3) **a call-site scan** (L1, like `crates/rapi/tests/unsafe_policy.rs`): every `.rs` file under `crates/` and `firmware/` is tokenised for `log` macros (`trace! debug! info! warn! error! log!`) and `log_raw`, and fails if any argument expression names a secret-carrying identifier (`pin`, `new_pin`, `current_pin`, `token`, `authorization`, `body`, `psk`, `wifi_psk`, `ap_psk`, `password`, `secret`, case-insensitive, as a path segment or field) outside an allowlist of reviewed sites. It is a tripwire, not a proof (a renamed binding passes), so the types stay the primary defence; (4) the L2 grep of every console answer and the esp-emu console during login, PIN change, system PUT with a PSK and AP-password PUT; (5) the code-review checklist line "no log of request bodies, headers or secrets" for every later change.

### D8. No serial CLI, no runtime log level
- CLI on UART2: rejected. On the real board that console needs a serial adapter on GPIO16 (the problem this change solves); it would be a second command entry point with its own parser, an RX driver on core 0 and no authentication model; the HTTP API covers every action.
- Runtime log level: not now. Every call site is `info` or `warn`; `rapi` lines are `info` and needed. When `debug` records appear, add `log_level` to the installer `PUT` (RAM, off at boot), additive.

### D9. Budgets (estimates; measured by tasks 4.3 and 5.3)

| Item | Estimate | Basis |
|---|---|---|
| Image size | +8–16 KB (command type, parser and classes ≈ 2–4 KB, link console exchange and guards ≈ 2–3 KB, three routes and DTOs ≈ 3–6 KB, ring ≈ 0.5 KB, call-site scan is a host test only); UI view ≈ 2–4 KB gzip in the UI bundle | against 1,074,560 B with images ≈ 670 KB: < 4 % of the headroom |
| Static RAM | +6 KiB in release (4 KiB ring, 2 KiB copy buffer); −2 KiB in `test`/`emu` images (the 8 KB ring is dropped) | competes with the heap regions; if free heap after all services falls under 80 KB, the copy buffer becomes a per-read heap allocation before the ring shrinks |
| Heap per reader | 0 between reads | nothing held |
| CPU, core 1 | one ≤ 322 B copy per log record (≈ 4 records/s), ≤ 5 µs each; reader chunks hold the critical section ≤ 3 µs | unmeasured |
| CPU, core 0 per read | ≤ 2 ms for a 2 KiB render (estimate) | measured with `/debug/stats` |
| Link share | ≤ 1 console exchange/s, idle slots only | D5 |

### D10. Interaction with in-flight changes
- **m1-firmware-integration:** D13 `GET /debug/log` and D14 "Log ring" now point to D3 (cross-references added); its `firmware-runtime` hook requirement says the console is not a test hook. D3 table gains `CONSOLE_REQ`/`CONSOLE_DONE` and D4 the console step (this change's task 4.2). Tasks 5.8 and 5.10 unaffected (no held connection). Its "Password stays private" check (4.1) may also read the console.
- **m1-api-v1:** consumed as written (sessions, guard, error format, latch). D7 "Rejected: commands over WS" unchanged. `api/openapi.yaml` gains the three operations and the error codes `console_disabled`, `link_not_ready`, `command_refused` (additive v1).
- **m1-rapi-link-and-constraints / m1-charge-control:** the link gains one exchange kind and console guards; their safety rules about the link's own decisions are unchanged (D5: the console exchange is invisible to the link's bookkeeping); their scenarios must still pass with console traffic running (task 2.3). `safety-reviewer` checks the D6 matrix against `reconcile.rs`.
- **Web UI v1 (plan M1 item 8):** the console view goes in the developer zone, mockup first.
- **Golden captures:** the console text is in the `rapi: <ms> TX|RX` format, so `tests/golden/log2rapi.py` turns a bench capture into a golden file without a serial adapter (task 6.3).
- `plans/` is no longer tracked (owner, 2026-12-10): the plan line added for this change is local only; this design and the spec are the durable reference.

## Failure modes

| Failure | Behaviour |
|---|---|
| Reader slow, stalled or gone | holds nothing; lines overwritten, `dropped` on its next read |
| Many LAN readers | bounded by the HTTP connection count; each read ≤ 2 KiB, chunked critical sections ≤ 3 µs |
| Log burst (resync, fault storm) | drop-oldest; core 1 never waits; the UART2 pipe has its own drop rule |
| Nova restart or power loss | history lost; new `boot` → `restarted`; `rapi_console` off; sessions gone; the controller keeps whatever a console set left (D6: only safe-direction states are not restored by the link; a resync re-sends the target) |
| Controller reboot during a console command | `link_lost` (or `ok` for `$FR`); the link's `$AB` path runs first; console waits for `Synced` |
| Link down | 409 `link_not_ready`; console shows the `$GV` probes |
| Core 1 stalled | 504 `outcome_unknown` after 6000 ms; core-0 lines continue |
| Console flood | one pending (503 `busy`), ≤ 1 exchange/s, idle slots only; run-state commands ≤ 1 per 60 s |
| Factory reset in progress | sets refused with 503 `busy`; reads allowed |
| Fault state | `$FS $FE $FD $FR` refused `fault` |
| Hostile input | total parser, fuzzed; body ≤ 1024 B; command ≤ 32 B; refusals before the link; only canonical or first-token text logged |
| Installer session expires or is revoked | next command 401; reads unaffected (user level) |
| `rapi_console` turned off with a command pending | that command completes; later ones refused |

## Risks / Trade-offs
- [The log is readable by anyone on the LAN, and from the internet behind an unauthenticated proxy] → hard secret rule with typed redaction, the call-site scan, L1 and L2 greps (D7); the shown identifiers are listed. Residual: a future careless log of a raw buffer under an unscanned name, caught only by review.
- [Console sets act behind the resolver for up to ≈ 1–2 s, or durably in the safe direction] → the D6 matrix, residuals R1–R4, the installer maximum bound, the 60 s spacing, the latch and fault refusals; `safety-reviewer` gates 0.2, 2.4 and 6.2.
- [A console exchange adds up to one exchange of delay to link work] → link work first, 1000 ms gap, one attempt (D5); L1 virtual clock and L2 relay timestamps.
- [Allow-list and catalogue from the v9 source; v8.2 not read] → task 1.2; an unknown command gets `$NK`.
- [The simulator's vflags collide; its `$FR` may not emit `$AB`] → the relay-closed part of the `$FR` guard is L1 and L3; the L2 `$FR` scenario uses the simulator's state C, and the relay's `reboot` if `$FR` gives no `$AB`.
- [Static RAM +6 KiB on the classic ESP32] → measured (task 4.3, L3 task 6.3); fallback in D9.

## Migration Plan
Additive. No stored data, no record change. Rollback is the previous image. `GET /debug/log` keeps its path. Groups 1–3 (host) can land before m1-firmware-integration group 5; group 4 needs its HTTP binding (5.1, 5.5) and the logger.

## Owner decisions (2026-12-10)
- **Q1 `rapi_console` lifetime:** runtime only, lost at every restart, panic or OTA; not stored, no config record, no factory-reset entry (D4). No timeout on top (D4).
- **Q2 commands:** reads plus bounded non-forbidden sets, each typed; forbidden always refused; `$SC` capped at the installer maximum; `$SY`/`$SV` refused as `managed`; Nova's re-apply shown (D1, D5, D6). Design choices within it: `V` required, no persistent set allowed, run-state commands ≤ 1 per 60 s, refused in a fault state or during a factory reset.
- **Q3 `$FR`:** allowed only when no charge is in progress (D5); this design also refuses it in a fault state and within 60 s of another console run-state command.
- **Q4 reading:** open on the LAN at `/api/v1/console`; commands stay installer-only (D4); secret rule hardened (D7).

## Open Questions
- Whether the picoserve binding exposes the peer address for the `console:` source line (D7).
- Whether OpenEVSE_Emulator's `$FR` emits `$AB` (task 5.2; changes only which L2 tool drives the scenario).
- Exact core-0 and core-1 costs (tasks 4.3, 5.3); they change no decision unless far above the estimates.
