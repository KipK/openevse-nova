# Design

## Context

- See proposal.md (Why). Requirements: `specs/debug-console/spec.md`. Reviews folded in: design review 0.1 and safety review 0.2 of af5afff (coordinator message, 2026-12-10).
- What exists (m1-firmware-integration, code at the time of writing):
  - `firmware/esp32/src/logger.rs`: a `log` backend that formats each record (≤ 320 B, `"{ms} {level} {target}: {args}"`) on the caller's stack, in any task on either core, and pushes it whole into a 4096 B `Pipe` under one `critical_section::with`; a `log_drain` task writes the pipe to UART2/GPIO16. A full pipe drops the record's tail, never blocks. The `emu` image writes straight to UART0. Level `Info` in every image (`main.rs` l.97). **No target filter** (l.26–27): records of every crate (esp-radio, embassy-net, picoserve) pass at `Info`.
  - `firmware/esp32/src/rapi_link.rs`: every TX frame and RX wire line (junk and async lines included) is logged as `rapi: <ms> TX|RX <escaped>` (`\r`, `\n`, `\\`, `\xhh`) at `Info`, the format `tests/golden/log2rapi.py` reads (its regex `rapi: (\d+) (TX|RX) (.*)$` is not anchored to the logger prefix).
  - `crates/rapi`: `Command` has no raw-string variant; installer-only commands need an `InstallerGrant` (m1-api-v1 D13). The link owns every exchange, one in flight, reply timeout 2000 ms, `failures_for_down` 3, polls `$GG` 1 s, `$GS` 5 s, `$GU` 10 s, `$GP` 30 s, heartbeat 30 s with a pulse every 10 s, target TTL 10 s (`link/config.rs`).
  - Link reconcile (`crates/rapi/src/link/reconcile.rs`): under a run target, capacity observed above the target (`$AT` field 3, `$GC`, `$GE`) is corrected (l.96–103), at most once per 1000 ms per value; with a stale target every `$SC` it sends is capped at 6 A (`send_a`, l.77–81) because `SetCurrentCapacity` ignores the heartbeat fallback flag; below-target capacity is not chased; under a **pause target current is not reconciled at all** (l.61–63); a wake target re-sends `$FE` when the controller is seen sleeping after Nova ran it (l.159–163); nothing is sent to a disabled or faulted controller (`untouchable`, l.249). **Known gap, outside this change:** l.97 compares the capacity with `target_a` instead of `send_a`, so a stale target does not correct a capacity between 6 A and the target; a separate `senior-dev` task verifies and fixes it. This change depends on that fix only through D5's `stale` refusal, which keeps console sets out of that state.
  - `crates/evse-core` `charger/run_state.rs`: a controller seen sleeping that Nova did not pause latches an **external stop** and cancels the resume (l.168–178), status "paused externally"; the off window (minimum off time, 60000 ms, charge-control spec "Minimum off time before a resume": no `$FE` within it "whatever the path") is tracked there (`too_soon_s`).
  - `crates/api`: installer sessions (`Bearer`, RAM, ≤ 2, idle 600 s, absolute 3600 s), guard (Host, Origin, JSON content type, size bounds), user level open on the LAN (m1-api-v1 D10), `ws::Hub` ≤ 3 WS clients, m1-api-v1 D7 "Rejected: commands over WS", D4 409 for state conflicts, the factory-reset latch every non-`Slots` source honours (D6).
  - m1-firmware-integration D13 planned `GET /debug/log` over an 8 KB ring in `test-hooks` images only; it was never built. Budgets (its D14): no-TLS image ≤ 1,074,560 B (images ≈ 670 KB, owner figure), free heap ≥ 80 KB, HTTP/WS tasks ≤ 48 KB static.
  - Single core: ESP32 errata CPU-3.10 and the v1.x chip findings may lead to a build that runs every task on one core (m0-foundations runtime decision pending). This design names the **control task** and the **network tasks**, not cores.
- Upstream (audit §1): production 4 MB builds define `ENABLE_FULL_RAPI`, so the raw console `/r` and MQTT `rapi/in/#` bypass installer protection. Nova must not reproduce this.
- **Controller command catalogue** (v9 source `open_evse/firmware/open_evse/rapi_proc.cpp` and `J1772EvseController.cpp`, read 2026-12-10; v8.2 checked by task 1.2, below):
  - `$G0 $G3 $G4 $G5 $GA $GC $GD $GE $GF $GG $GH $GI $GM $GO $GP $GR $GS $GT $GU $GV $GY $GZ`: each formats a reply, no argument, no side effect (l.662–896). `$GI` on M328P prints 6 raw MCU-id bytes.
  - `$F0` (LCD updates on/off), `$F1` button short press (BTN_MENU), `$FB` LCD backlight colour (volatile), `$FC` reset fault counters and total energy, `$FD` disable: `Disable()` opens the relay at once, a "panic stop" (`J1772EvseController.cpp` l.729–737), `$FE` enable, `$FF` features (EEPROM), `$FO` **panic temperature** threshold (l.375, despite its "print to LCD" comment), `$FP` LCD print (volatile), `$FR` reboot (no reply, `$AB` follows), `$FS` sleep: waits for the EV before opening. `Sleep()` and `Disable()` overwrite a fault state, so `$FS` or `$FD` then `$FE` clears a fault by RAPI (safety review 0.2).
  - `$S0` LCD type (EEPROM), `$S1` RTC, `$S2` ammeter calibration mode, `$S3` time limit, `$S4` auth lock, `$S5` Mennekes lock, `$SA` ammeter scale/offset (EEPROM), `$SB` boot lock release, `$SC` current (`V` volatile, none = EEPROM, `M` hardware max), `$SH` charge limit, `$SK` total kWh (EEPROM), `$SL` service level (EEPROM, changes the current range), `$SM` voltmeter calibration (EEPROM), `$SR` relay enable flags (EEPROM), `$ST` delay timer (EEPROM), `$SV` voltage, `$SY` heartbeat; `$T*` test commands; `$Z0`.
  - J1772 states C 0x03 (charging), D 0x04 (vent required); vflag 0x0040 `ECVF_CHARGING_ON` = relay closed (`J1772EvseController.h` l.28–29, l.108). The OpenEVSE_Emulator's vflags collide (rapi-protocol skill): the relay-flag part of the guards is L1 and L3.
  - **Task 1.2 facts (2026-12-14, source read, L1):** `open_evse` master 843596c carries `VERSION "8.2.3"` (`open_evse.h` l.45; the test EVSE reports 8.2.3.EU) and `origin/release/9.0.0` c123f8e is v9; between them `rapi_proc.cpp` differs only in the `$GI` text, and `SetCurrentCapacity`, `Sleep`, `Disable`, `Enable`, `Reboot`, the POST and the GFI self-test are unchanged, so every fact below holds for v8.2 and v9.
    - Handlers of the D1 sets: `$SC n V` (`rapi_proc.cpp` l.503–536) is volatile for any third token other than `M`, clamps below 6 A (`rc` 1, value 6) and above the maximum (`rc` 2), and is refused (`rc` 1) by the temperature guard; only `$SC` without a third token writes EEPROM. `$FS` (l.403) → `Sleep()`: state sleeping, pilot +12 V, the relay opens later once the current is ≤ 1 A or after 3 s; `$FD` (l.304) → `Disable()`: pilot −12 V, then `chargingOff()` without the emergency flag, which on `RELAY_ZC_SWITCH` builds waits for zero current (`$FD` is refused while charging, D5); `$FE` (l.308) → `Enable()` acts only from disabled or sleeping (state set to unknown); `$FP` needs ≥ 4 tokens and no hard fault; `$FB` is not range-checked by the controller (D1 bounds it to 0..=7) and is a no-op unless the LCD is RGB. None of `$FS $FE $FD $FR $FP $FB` writes EEPROM; no argument of them is parsed.
    - `$AT`: sent only outside a RAPI command, after the reply (`response()` l.944, then `RapiSendEvseState()` l.952), so `$OK`/`$NK` always precedes it; `$FS` and `$FD` produce one after their reply, `$SC n V` only when the capacity changed (and not under the A-with-vehicle or B/C-without-vehicle suppression), `$FE` none at once (state unknown; the next transition sends it), `$FR`, `$FP` and `$FB` none.
    - `$SC n V` reply: `$OK <cap>` or `$NK <cap>` with `GetCurrentCapacity()` in both (l.528–532, `response()` l.971–985), e.g. `$SC 5 V` → `$NK 6`; a wrong token count gives a bare `$NK`. This confirms the D5 reply observation for both versions.
    - `$FR` → `$AB`: `Reboot()` (l.348–365) waits 3 s if charging (refused while charging, D5), then the 1 s watchdog (AVR; SAMD resets at once); `setup()` waits 400 ms, the LCD splash 1500 ms, the POST about 1.15 s with no vehicle, the GFI self-test about 1 s of pulses plus up to 3 s of waits and 1 s more; `$AB` is sent after the POST (`J1772EvseController.cpp` l.1393), before the boot-lock loop and before the watchdog is enabled. Estimate 4.5 s (no LCD) to about 6 s (LCD), up to about 9 s with every wait at its bound: within the 10000 ms of D5. A POST fault delays `$AB` (2-minute retry, or no return under `UL_COMPLIANT`), which ends the console request `unconfirmed` as designed. Not in the source: the bootloader delay. No allow-list or bound change follows from these facts.
  - OpenEVSE_Emulator implements `$FR` and `$FD` (`src/emulator/rapi.py` l.67–69); whether its `$FR` emits `$AB` is unverified (task 5.3).

## Goals / Non-Goals

**Goals:** see Nova's log and the controller traffic on any unit over the LAN without a serial adapter; let an installer or agent probe the controller with reads and a bounded set of state commands; keep forbidden commands unrepresentable; never exceed the installer maximum; never defeat the comms-loss fallback, the minimum off time or a fault; never send after the sender was told 504; never delay control by more than one link exchange; never block the control task on a reader; show what Nova does after a console command; cost little flash and RAM; work on a single-core build.

**Non-Goals:** persistent controller settings from the console (`InstallerCommand` tools, a separate change); push streaming; persistent logs; run-time log levels; a serial CLI (D8); RAPI over MQTT.

## Decisions

### D1. What the console may send: one typed `ConsoleCommand` (owner decision 2026-12-10, Q2; safety-relevant)

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| A. Reads only (first draft) | smallest | none on the controller | superseded by the owner decision |
| **B. Reads plus bounded sets, each a typed variant with its own guards (chosen, owner decision 2026-12-10)** | `ConsoleCommand` ≈ 250 lines in `rapi`, guards in the link (D5) | transient effects that Nova restores, safe-direction effects it keeps; residuals in D6 | nothing: a new variant is one reviewed addition |
| C. Upstream style: raw line with a deny-list | small | one missed spelling reaches the controller; forbidden by AGENTS.md | — |

`rapi::ConsoleCommand`, separate from `Command` and `InstallerCommand`, with no conversion into either:

| Variant | Wire | Guards (D5), checked at submit and again when the link picks it |
|---|---|---|
| `Read(ConsoleRead)` | one of the 22 `$G` codes, no argument | link synced |
| `SetCurrentVolatile(a)` | `$SC a V` | 6 ≤ a ≤ installer maximum in force (`above_installer_max`); target fresh and heartbeat allowed (`stale`); reset latch (`busy`) |
| `Sleep` | `$FS` | not faulted (`fault`); 60 s spacing (`too_soon`); `stale`; latch |
| `Disable` | `$FD` | as `Sleep`, plus not charging (`charging`): `Disable()` opens the relay under load |
| `Enable` | `$FE` | as `Sleep`, plus the charger's minimum off time (`too_soon`), installer maximum ≥ 6 A (`above_installer_max`), and observed capacity known, read within 5 s, and ≤ min(current Nova last applied, the charger's effective cap in force) (`capacity_mismatch`) |
| `Restart` | `$FR` | not charging (`charging`), not faulted, 60 s spacing, latch (owner decision 2026-12-10, Q3) |
| `LcdPrint { x, y, text }` | `$FP x y text` | the `Command::LcdPrint` text check (text sent as typed), at most 6 words: the controller's tokenizer refuses a frame of more than 10 tokens (`rapi_proc.cpp` l.209–213, `ESRAPI_MAX_ARGS`) and the link appends the sequence id (code review of 1.1, 2026-12-14) |
| `LcdBacklight(c)` | `$FB c`, 0..=7 | none |

- **`V` is required, never forced.** `$SC 16` without `V` is the persistent EEPROM write (an `InstallerCommand`): refused `forbidden` with the hint "volatile only: `$SC 16 V`".
- Encoding reuses `Command::write_body` for `$SC n V`, `$FS`, `$FE`, `$FD` and `$FP`; `$FR`, `$FB` and the reads have their own arms. The link encodes at send time with its own sequence id and checksum; its console entry takes a `ConsoleCommand`, never bytes or a `Frame`; the firmware writes only frames from `Link::poll_transmit`. Forbidden commands cannot be expressed: the type has no variant for them.
- `ConsoleCommand::parse(&[u8]) -> Result<ConsoleCommand, ConsoleRefusal>` is total: leading and trailing spaces of the whole input trimmed; tokens separated by exactly one space (a doubled space is `invalid`; nothing is collapsed, so `$FP` text is sent as typed or refused, never rewritten); optional `$`; case-insensitive command letters; ≤ 32 bytes; printable ASCII only; `:`, `^` or `*` anywhere is `invalid`. Parse-level classes (422):

| Reason | Commands | Why |
|---|---|---|
| `forbidden` | `$SC n` (no `V`), `$SC n M`, `$FF D F G R T V O Z P L 0`, `$FF E`, `$Z0`, bare `$SK`, `$FC`, `$SY 165`, `$FO`, `$SA`, `$S2`, `$SL`, `$SR` | weaken a controller safety check or limit (overcurrent uses the ammeter; `$SL` changes the current range; `$FO` the panic temperature; `$SR` the relays), or write the controller's hardware or EEPROM limits |
| `managed` | `$SY` (any form), `$SV`, `$SB`, `$FF B`, `$FF <letter> 1`, `$F1` | the link owns them: `$SY` is the comms-loss fallback (a console `$SY i a` could set a fallback above 6 A, which silently disables comms-loss protection); `$SV` is the lost-reboot voltage reference and the energy basis; `$SB` is sent last in resync; `$FF` goes through the link's read-before-write feature path; `$F1` presses the button Nova took over |
| `unmanaged` | `$S0`, `$S1`, `$S3`, `$S4`, `$S5`, `$SH`, `$SK n`, `$SM`, `$ST` | persist something Nova does not manage, or make the controller stop or start on its own, which the link never undoes |
| `unsupported` | `$F0`, `$T*`, any other or unknown code | no use in M1 |
| `invalid` | empty, > 32 B, non-printable, `: ^ *`, doubled spaces, wrong argument count or range | — |

  No persistent set is allowed, including the harmless ones (`$S0`, `$S1`): "no EEPROM write from the console" is simpler to review than a list of harmless ones.

### D2. Transport: HTTP polling with a cursor, streamed

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A. `GET /api/v1/console?after&boot`, client polls (UI 1 s) (chosen)** | one route, cursor logic in `api` (host-tested) | latency ≤ the poll period; ≈ 1 request/s per open console | nothing; push can reuse the ring |
| B. WebSocket `/api/v1/console`, user level | a WS session kind; no auth problem with open reads | takes one of the 3 WS slots shared with the UI and HA event streams: two open consoles could lock HA out (503 `too_many_clients`) | — |
| C. New message type on `/api/v1/events` | small | every event client pays for log traffic; its queue of 8 messages cannot carry bursts | — |

- Polling holds no connection, so the `http-server` budget ("≥ 4 HTTP connections beside ≤ 3 WS") and m1-firmware-integration task 5.10 are unchanged; LAN readers are bounded by the HTTP connection count. A reader that stops holds nothing; the 2 s write timeout bounds one answer.
- The answer is streamed (D3 reader), with chunked transfer encoding if picoserve 0.21 offers it (unverified, task 4.2), else a body delimited by `Connection: close` (one connection per poll, acceptable at 1 request/s).
- Commands stay a separate installer `POST` (m1-api-v1 D7 "Rejected: commands over WS").

### D3. The ring, the writer and the reader

- `api::console::LogRing<const N: usize>`, `N = 4096`, a static in the firmware: a byte ring of whole lines (`\n`-terminated), a `u32` count of bytes ever written (`head`) and the offset of the oldest whole line (`tail`). A line that does not fit advances `tail` past whole lines (drop-oldest); a line longer than `N` is cut to `N - 1` bytes plus `\n`. Pure, `no_std`, no allocation, L1-tested against a `Vec` model.
- **What goes in** (the logger has no target filter today): records whose target belongs to Nova's crates (`nova_esp32`, `rapi`, `evse_core`, `api`, `config`, `nvs_map`, and the `rapi`/`console` targets) at the configured level, and `Warn` and above from any other crate. The UART2 drain keeps receiving everything as today.
- **Writer escaping:** the ring writer stores each record as one line of printable ASCII: every byte outside 0x20..=0x7E inside the record (including `\r`, `\n`, other control bytes and every non-ASCII byte) becomes `\xhh`, then one `\n` ends the line. So no record can produce two lines, an SSID or any other logged value cannot fake a `rapi: … TX` line, and the ring holds no invalid UTF-8 (non-ASCII SSIDs show as `\xhh`). The `rapi:` lines are already escaped by `log_raw`, so they are stored unchanged and stay readable by `log2rapi.py`; that script's regex is anchored to the logger prefix with target `rapi` (task 4.5), so a `rapi:` substring inside another record is never taken for a frame.
- **Cursor:** a read with `after = c` and the current `boot` returns lines from `max(c, tail)`; `dropped = tail - c` when `c < tail`; `c > head` or another `boot` is a restart (`restarted: true`, from `tail`). `head` wraps after 4 GiB (≈ 200 days at 250 B/s): a cursor outside `[tail, head]` reads as a restart, an accepted glitch.
- **Boot identifier:** 32 bits from the TRNG, drawn once when the HTTP server starts (after the radio, m1-firmware-integration D13). It only tells boots apart; not a secret.
- **Reader (streamed, no static buffer):** the route copies ≤ 256 B of whole lines at a time into a stack buffer, **one critical section per piece** (≈ 2–3 µs, estimated), re-checking that its position is still at or after `tail` (if the writer overtook it, it jumps to the new `tail` and adds the gap to `dropped`); it writes the piece JSON-escaped (only `"` and `\` need escaping, the text being printable ASCII), yields, and goes on until 2048 B of text or the head. The JSON is `{"boot":…,"text":"…","next":…,"dropped":…,"restarted":…,"more":…,"rapi_console":…}`: text first, then the fields known only at its end. **Bound:** escaping at most doubles the text, so the body is ≤ 2 × 2048 + 192 B = 4288 B. Reading never writes a log line (no feedback loop between readers and the ring).
- **Size:** about 1.3 link exchanges/s at the default polls, each a TX, an RX and often an `$AT` line of ≈ 55 B, plus log lines → ≈ 250 B/s: 4 KiB holds ≈ 15 s, enough for a 1 s poller and a short replay on connect. The same ring serves `GET /debug/log` in `test-hooks` images; L2 checks that need the whole boot read the esp-emu console.

### D4. Access and the `rapi_console` toggle

- **Reading: user level, open on the LAN (owner decision 2026-12-10, Q4),** as upstream's console: `GET /api/v1/console`, behind the API guard (Host, Origin), no `Authorization`. Consequence: the secret rule is a hard requirement (D7). Behind an unauthenticated internet-facing reverse proxy (m1-api-v1 D9 residual) the log is readable from the internet; the UI help says so, as for user level.
- **Commands: installer session only, and only while `rapi_console` is on.**
- **`rapi_console`: a runtime-only installer toggle (owner decision 2026-12-10, Q1).** A RAM flag in the network tasks, set with an installer session by `PUT /api/v1/installer/console {rapi_console}` (API and UI). Never stored in `nvs`: no config record, no `m1-config` schema change. **It is off** after any restart (power cycle, requested restart, panic, watchdog, OTA), **and is cleared** when a factory reset is accepted, when the PIN changes, and when no installer session is live any more (logout, expiry, revocation). Liveness is computed from the session expiry clock (idle 600 s, absolute 3600 s), not from presence in the session table, which may still hold an expired entry. The last case is checked on every login (before the new session is created), logout and revocation, on every console request, and by the 1 s supervisor tick, so a new login never finds the toggle left on by an earlier, ended session. Every change is logged (`console: rapi_console on|off (<cause>)`).
  - **Timeout on top: not added.** The toggle ends with the last session (≤ 600 s idle, ≤ 3600 s absolute); what it unlocks is bounded (D5); a shorter timeout would cut bench sessions.
- Routes:
  - `GET /api/v1/console?after=<u32>&boot=<8 hex>` (user) → 200, body of D3. Parameters optional; malformed → 400 `invalid_field`. Path ≤ 46 B.
  - `PUT /api/v1/installer/console {rapi_console: bool}` (installer) → 200 `{rapi_console}`.
  - `POST /api/v1/installer/console/rapi {command: string ≤ 32 B}` (installer) → 200 `{id, command, outcome, reply, effect}`: `command` canonical; `outcome` `ok | nk | unconfirmed | link_lost | expired`; `reply` the reply tokens after `$OK`/`$NK`, without sequence id and checksum, escaped as console lines (`\xhh` for any byte outside 0x20..=0x7E, so `$GI`'s raw bytes are safe), ≤ 48 B before escaping; `effect` per D6.
  - Errors: 401; 409 `console_disabled`; 422 `command_refused {reason}` for the parse classes of D1 and `above_installer_max`; 409 `command_refused {reason}` for state conflicts (`fault`, `charging`, `stale`, `capacity_mismatch`, `too_soon` with `retry_after_s`), as m1-api-v1 D4 uses 409; 409 `link_not_ready`; 503 `busy` (a console command pending, or the factory-reset latch); 504 `outcome_unknown` (D5).
  - Check order: guard, session, body, toggle, parse (network task), then the control task (D5).

### D5. Command path, guards and link scheduling (safety path)

- **Mailbox:** `CONSOLE_REQ: Channel<CS, ConsoleRequest, 1>` (network → control; full → 503 `busy`; then the control wake) with `ConsoleRequest { id: u32, cmd, send_by_ms }`, and `CONSOLE_DONE: Signal<CS, (u32 id, ConsoleOutcome)>` (control → network). `CS` is esp-hal's critical-section mutex, which works the same on one core or two; the pair needs no core assignment. Two new rows of the m1-firmware-integration D3 table.
- **Deadline, so a late send can never follow a 504:** `send_by_ms = submit + 3000`. The control task drops a request it takes at or after `send_by_ms` (`expired`); the link never picks a console frame at or after `send_by_ms`; and the firmware checks `now < send_by_ms` again **right before the UART write** of a console frame (`Link::console_send_by()` for the frame just returned by `poll_transmit`): past it, the frame is not written and `Link::console_not_sent(now)` ends it as `expired` with its sequence id unused. A UART write that started before `send_by_ms` may finish up to ≈ 3.5 ms after it (≤ 40 B at 115200 baud); the 504 comes ≥ 3000 ms later, so no frame is ever written after a 504. The network handler waits for its own id until `send_by_ms + reply_bound + 1000 ms` (`reply_bound` 2000 ms, 10000 ms for `$FR`): 6000 ms, or 14000 ms for `$FR`; only after that does it answer 504 `outcome_unknown`, when the frame can no longer be sent and any reply bound has passed. The network-side busy slot is held until the outcome with that id arrives or that wait ends, whichever comes first, so a second request cannot enter while the first can still be sent. Ids are a `u32` counter: a handler accepts only the outcome carrying its id and, on an outcome with another id, keeps waiting (never answers from it); outcomes are produced in request order (depth-1 channel), so a `CONSOLE_DONE` overwrite ("latest wins") can only replace an outcome whose handler has already given up.
- **Control-turn step** (m1-firmware-integration D4): after step 3 (so `handle_tick(now)` of step 2 has advanced the link clock and expired a pending console command past its `send_by_ms`, whose outcome is signalled first), take `CONSOLE_REQ` and call `charger.console_submit(now, request)`, which itself expires the request if `now ≥ send_by_ms`; after every `handle_bytes`/`handle_tick`, take `charger.take_console_outcome()` and signal `CONSOLE_DONE`. Copies only; nothing awaits. The `Charger` passes the link its installer maximum, its effective cap in force (`Resolution::permitted_ma`, the minimum of every active cap, computed whether the target runs or pauses; 0 when none), the reset latch (the value it already gets each turn for `hold_local_resume`) and the earliest `$FE` time of its off window (`now + too_soon_s(now) × 1000`), refreshed every turn.
- **Guards, at submit and again when `poll_transmit` picks the command** (a failed re-check ends the command with that reason; the API answers the same error either way). From the link's freshest state:
  - `link_not_ready` unless `Synced`;
  - sets: `busy` while the reset latch is held (m1-api-v1 D6); `stale` unless `target_fresh() && heartbeat_allowed()`: with a stale target the link stops pulsing and caps its own `$SC` at 6 A so the controller's heartbeat fallback holds, and a console `$SC 32 V` would lift that 6 A (`SetCurrentCapacity` ignores the fallback flag);
  - `$SC a V`: `above_installer_max` when a exceeds the installer maximum in force (amps, rounded down);
  - `$FS $FE $FD $FR`: `fault` when the latest state is 0x04..=0x11 (`Sleep()`/`Disable()` overwrite a fault, so `$FS`/`$FD` then `$FE` would clear it by RAPI; required by safety review 0.2); `too_soon` with `retry_after_s` within 60 s of the previous console frame of this group **sent** (counted from the send, not from acceptance);
  - `$FE`: also `too_soon` while the charger's minimum off time runs (charge-control "whatever the path"), `above_installer_max` while the installer maximum is below 6 A, and `capacity_mismatch` unless the observed capacity is known and ≤ min(`current_applied_for`, the effective cap in force) (D6 R2). The effective cap matters under a pause: the link sends no current then, so `current_applied_for` can be older than an installer maximum, user limit or (M2) shedding cap lowered during the pause; a capacity reading older than `current_range_active_ms` (5000 ms; the idle `$GC` poll is 30 s) is refreshed with a `$GC` first;
  - `$FD`, `$FR`: `charging` when the latest state reading shows state C or D or the relay-closed vflag (0x0040);
  - any guard reading the controller state first refreshes a reading older than `status_ms + reply_timeout_ms` with a `$GS` (the rule the link already applies before its own `$FS`).
- **Scheduling:** `Link::submit_console` stores at most one pending command; `poll_transmit` picks it **last**: only while `Synced`, only when no resync step, reconcile frame, pulse, poll or feature step is due, only when `now ≥ last_console_end + 1000 ms`, and only before `send_by_ms`. One attempt, matched by sequence id. Outcomes: `$OK` → `ok`; `$NK` with seq → `nk`; timeout or bare `$NK` → `unconfirmed`; `$AB` or link down first → `link_lost`; not sent by `send_by_ms` → `expired`. Any console timeout except `$FR`'s counts toward `failures_for_down` (same line, real evidence).
- **Invisible to the link's bookkeeping, with one observation:** a console exchange never updates the target, the run-command level (`RunCommand`), the snapshot or the feature state. One exception, observation only: the reply to a console `$SC a V` sets the link's observed capacity to **the value printed in the reply** (v9 prints `GetCurrentCapacity()` in `$OK` and `$NK`; task 1.2 confirms), never the typed value, and only if no `$AT` or `$GC` capacity reading arrived after the console frame was sent (a newer reading wins). So the above-target correction does not depend on the controller sending `$AT` after `$SC` (v9 does; v8.2 unverified, task 1.2); a reply without a value, or none, schedules a `$GC` as the next link work. The link's own decisions still never emit `$FD` (m1-charge-control and m1-rapi-link-and-constraints `rapi-link` scenarios): `$FD` exists only as a console command.
- **`$FR` path:** no reply is expected. The link waits up to 10000 ms for `$AB` (`ok`), else `unconfirmed`; the `$FR` itself does not count toward `failures_for_down`. During the controller's reboot the link's polls fail as for a natural reboot (the link may go `down` and probe `$GV`); on `$AB` it runs its controller-reboot handling (m1-rapi-link-and-constraints D8: re-send the target in force at once, resync `$GV $GY ($SY) $SV $GE $GC $GS`, `$SB` last, so the boot lock keeps current off until Nova's limits are in place). The time to `$AB` is unmeasured (task 1.2 asks the source, L3 task 6.3 measures).
- **Starvation bound:** link work always wins when due, and a console exchange starts ≥ 1000 ms after the previous one ended: at most one console exchange per second. A due link frame waits for at most one console exchange in flight: ≈ 35 ms typical (bench round trip, m1-firmware-integration Owner answers QC), the 2000 ms reply timeout at worst. Heartbeat: a pulse every 10 s against 30 s absorbs it. A user limit decrease waits behind at most one console exchange, the bound of a poll in flight.
- **Single core:** the design holds when the control and network tasks share one core: the mailbox is a critical-section pair, and the reader yields between 256 B pieces, so a burst of reads delays the control task by at most one piece. In that build the control executor **shall** run at a higher priority than the network executor (an esp-rtos interrupt executor), so a busy network task never delays a due link frame (spec "Console readers never slow control"); task 5.3 runs on a single-core build too.

### D6. What Nova does after a console set, the notice, and the residuals (safety analysis)

Each accepted set returns an `effect` and logs a notice before its frame (`console: #<id> note: …`). When the link then sends a frame that undoes it, the firmware logs `console: #<id> re-applied by Nova` right before that TX line: the link tags the first reconcile frame (current correction or `$FS` re-send) within 10 s of a console set's reply.

| Console command | Nova's target | What Nova does | `effect` | Bound / residual |
|---|---|---|---|---|
| `$SC a V`, a > target | run | lowers it back at once from the reply's observed capacity (D5), ≤ 1 per 1000 ms per value | `restored` | R1 |
| `$SC a V`, a ≤ target | run | keeps it: the link never chases below the target; restored on the next target change, controller maximum change, state change or resync | `kept` | lower current only |
| `$SC a V` | pause, Off, gate closed | keeps it (no current reconcile under pause); the controller does not charge; a console `$FE` is then refused `capacity_mismatch` while a > min(current Nova applied, effective cap); Nova's next run target sends its value | `kept` | no current |
| `$FS` | run (no wake) | keeps the controller asleep | `kept` | no current |
| `$FS` | run, wake | keeps it asleep: the charger latches the sleep as an **external stop** and cancels its resume (`run_state.rs` l.168–178), so the link's `$FE` re-send under a wake target (`reconcile.rs` l.159–163) does not fire; status "paused externally"; a user resume ends it | `kept` | no current |
| `$FE` | pause, Off, gate closed | pauses again: `$FS` re-sent ≤ 1000 ms after the active state is seen | `restored` | R2 |
| `$FE` | run, controller asleep (found asleep at boot, external stop) | keeps it running | `kept` | R3 |
| `$FE` | any, boot lock still held | arms a start only: the controller starts when Nova releases the boot lock under its own rules | `kept` | R6 |
| `$FD` (refused while charging) | any | nothing: the link never touches a disabled controller; user commands answer `controller_disabled` | `not_undone` | R4 |
| `$FR` (refused while charging) | any | the `$AB` path of D5 | `restored` | R5 |
| `$FP`, `$FB` | — | nothing; the controller's display updates overwrite them | `none` | — |
| reads | — | nothing | `none` | — |

- **No console set leaves the controller with more current than Nova allows, beyond R1 (bounded by the installer maximum) and R2 (bounded by every cap in force).** The states Nova does not undo are lower current, asleep and disabled (reached only without a charge in progress), each with a visible state and a recovery path; and the run state after `$FE` on a run target, which Nova allows anyway. No console command writes the controller's EEPROM, touches the heartbeat or clears a fault.
- **Residuals** (installer session and runtime toggle required; for `safety-reviewer`):
  - **R1.** After a console `$SC a V` above the target, the current may exceed the effective cap for one exchange plus ≤ 1000 ms: the user and temporary limits, load shedding (M2) and solar or schedule caps (M2+), never the installer maximum (the installation's limit) nor the controller's own maximum. If the control task stalls right after the console `$SC`, the correction does not come; the comms-loss bound applies (pulses stop after the 10 s target TTL, the controller falls back to 6 A at most 30 s after the last pulse: ≤ 40 s at a ≤ the installer maximum, m1-firmware-integration failure modes).
  - **R2** (amended by safety re-pass F1). A console `$FE` against a pause, Off or closed-gate target closes the relay for ≈ one exchange plus ≤ 1000 ms before Nova's `$FS`, at a capacity ≤ min(the current Nova last applied, the effective cap in force), read within 5 s (the `capacity_mismatch` guard): never above any cap in force, the installer maximum included, even one lowered during the pause. Chosen over refusing console `$SC` under a pause: the guard sits where the hazard occurs and also covers a console `$SC` sent under a run target just before the target turned to pause. Residual: the gate itself (pause, Off, closed gate) is bypassed for that short close; relay wear is bounded by the 60 s spacing and the minimum off time to one console-driven close per minute after Nova's own off window. A closed gate with no cap at all (not commissioned) refuses the `$FE` outright.
  - **R3** (owner, 2026-12-10). A console `$FE` on a run target resumes without the core's resume decision (an external stop, a controller found asleep at boot). It cannot skip the minimum off time.
  - **R4.** After a console `$FD` (no charge in progress), the controller stays disabled across a Nova restart (the controller is not restarted) until an installer logs in, turns the toggle on and sends `$FE` or `$FR`, or the controller is power-cycled.
  - **R5.** A console `$FR` with the controller's boot lock disabled (`$GE` 0x2000, v9) behaves like a natural controller reboot without a boot lock: the link's lost-reboot detection and re-send apply (m1-rapi-link-and-constraints D8).
  - **R6.** A console `$FE` while the boot lock is held arms a start only; the controller starts when Nova sends `$SB`, under Nova's rules.
  - **R7** (owner: single PIN, no timeout). Overlapping installer logins (a new session before the previous one expires) keep the toggle on indefinitely; each session still expires on its own clock.
  - **R8.** Records of other crates at `Warn` and above (esp-radio, embassy-net, picoserve) reach the open log; their content is not under Nova's control, but none of those crates is given a secret (Wi-Fi credentials go to the radio driver, which is not known to log them at `Warn`: unverified, checked by the L2 grep of task 5.4).
  - **R9** (F4). A console frame whose UART write started just before `send_by_ms` may finish ≤ 3.5 ms after it; the sender's 504 comes ≥ 3000 ms later, so it is never preceded by a later write.
- **Heartbeat:** untouched. `$SY` is `managed`; no console command changes the interval, the fallback or the pulses; every set is refused while the target is stale (`stale`), so the 6 A fallback is never lifted from the console.

### D7. Traceability and secrets (hard requirement after Q4)

- Lines written by the console path (target `console`): in the network task `console: #<id> installer <canonical> queued` or `console: #<id> installer refused <reason> <shown>`, where `<shown>` is the canonical form when the input parsed as a known command, else only its first token when it matches `$?[A-Z][A-Z0-9]`, else nothing: arbitrary text an installer types never reaches the open log. In the control task: `console: #<id> note: <effect>`, `console: #<id> sent seq <SS>` just before the usual `rapi: … TX` line, `console: #<id> <outcome>`, and later `console: #<id> re-applied by Nova` (D6). A TX line without a preceding `console: … sent` line is the link's own. Toggle changes are logged (D4). The peer IPv4 is added to the `queued`/`refused` line if the picoserve binding exposes it (unverified).
- **An accepted `$FP` text appears in its TX line**, on the open log: the UI says so next to the command box.
- **Never in the ring:** installer PIN (first claim, login, change, factory-reset confirmation), session tokens or any part of them, any request body or `Authorization` header, Wi-Fi passphrase, AP password. Session identifiers are the tokens themselves (m1-api-v1 D11) and the claim secret is the first PIN.
- **Shown, not secret:** Wi-Fi SSID and BSSID (`wifi.rs` station info; broadcast over the air), MAC-based device id (already in `GET /info`), IPv4 addresses (`net.rs`), hostname, controller firmware and RAPI versions, the controller MCU id (`$GI`), RAPI values, `$FP` texts. Today's call sites (`firmware/esp32/src/*.rs`, read 2026-12-09) print nothing else; records of other crates enter the ring only at `Warn` and above (D3).
- **Defences:** (1) types: `config::Secret`, `config::PinRecord`, `SystemConfig`, `api::session::Token`, `Sessions`, `route::Request`, `SystemUpdate` have redacting `Debug` and no `Display`; (2) an L1 test formats each with known secret bytes and finds none; (3) a call-site scan (L1, in the style of `crates/rapi/tests/unsafe_policy.rs`): every `.rs` file under `crates/` and `firmware/` is tokenised for `log` macros and `log_raw`, and fails if an argument names a secret-carrying identifier (`pin`, `new_pin`, `current_pin`, `token`, `authorization`, `body`, `psk`, `wifi_psk`, `ap_psk`, `password`, `secret`, case-insensitive, as a path segment or field) outside a reviewed allowlist; a tripwire, not a proof; (4) the L2 grep of every console answer and the esp-emu console; (5) the code-review checklist line "no log of request bodies, headers or secrets" for every later change.

### D8. No serial CLI, no runtime log level
- CLI on UART2: rejected. On the real board that console needs a serial adapter on GPIO16 (the problem this change solves); it would be a second command entry point with its own parser, an RX driver and no authentication model; the HTTP API covers every action.
- Runtime log level: not now. Nova's call sites are `info` or `warn`; `rapi` lines are `info` and needed. When `debug` records appear, add `log_level` to the installer `PUT` (RAM, off at boot), additive.

### D9. Budgets (estimates; measured by tasks 4.3 and 5.3)

| Item | Estimate | Basis |
|---|---|---|
| Image size | +8–16 KB (command type, parser, classes ≈ 2–4 KB; link console exchange and guards ≈ 2–3 KB; three routes and DTOs ≈ 3–6 KB; ring and writer ≈ 1 KB); UI view ≈ 2–4 KB gzip in the UI bundle | against 1,074,560 B with images ≈ 670 KB |
| Static RAM | +4 KiB (the ring), in every image kind | `.bss`; the 8 KB `test-hooks` ring of m1-firmware-integration D14 was never built, so nothing is saved |
| Stack | one 256 B piece buffer in the HTTP task serving a read; the 320 B record buffer of the logger already exists | inside the D14 HTTP task budget (≤ 48 KB static for 9 tasks, its per-task stack included); re-checked against the measured stack high-water of task 7.1 of m1-firmware-integration (task 4.3 here) |
| Heap per reader | 0 | nothing held between reads, no allocation per read |
| CPU, control task | one ≤ 322 B escaped copy per log record (≈ 4 records/s), ≤ 5 µs each; reader pieces hold the critical section ≤ 3 µs | unmeasured |
| CPU, network task per read | ≤ 2 ms for 2 KiB (estimate), with a yield per 256 B piece | measured with `/debug/stats` |
| Link share | ≤ 1 console exchange/s, idle slots only | D5 |

### D10. Interaction with in-flight changes
- **m1-firmware-integration:** D13 `GET /debug/log` and D14 "Log ring" now point to D3 (cross-references); its `firmware-runtime` hook requirement says the console is not a test hook. D3 table gains `CONSOLE_REQ`/`CONSOLE_DONE`; D4 gains the console step and passes the latch (task 4.2 here). Tasks 5.8 and 5.10 unaffected.
- **m1-api-v1:** consumed as written (sessions, guard, D4 status codes, D6 latch). D7 unchanged. `api/openapi.yaml` gains the three operations and the codes `console_disabled`, `link_not_ready`, `command_refused` (additive v1).
- **m1-rapi-link-and-constraints / m1-charge-control:** the link gains one exchange kind, guards and the `$SC` reply observation; their safety rules about the link's own decisions are unchanged; their scenarios must pass with console traffic running (task 2.4). Depends on the separate fix of `reconcile.rs` l.97 (`send_a`) only as far as D5's `stale` refusal relies on it never being reached from the console.
- **Web UI v1 (plan M1 item 8):** the console view goes in the developer zone, mockup first.
- **Golden captures:** console text in the `rapi: <ms> TX|RX` format feeds `tests/golden/log2rapi.py` once its regex is anchored (task 4.5).
- `plans/` is no longer tracked (owner, 2026-12-10): this design and the spec are the durable reference.

## Failure modes

| Failure | Behaviour |
|---|---|
| Reader slow, stalled or gone | holds nothing; lines overwritten, `dropped` on its next read |
| Many LAN readers | bounded by the HTTP connection count; pieces of ≤ 256 B, critical sections ≤ 3 µs, a yield per piece; reads write no log |
| Log burst | drop-oldest; the control task never waits; the UART2 pipe has its own drop rule |
| Hostile log content (SSID with CR/LF, raw `$GI` bytes) | escaped to `\xhh` in the ring and in `reply`: one record, one line; no fake `rapi:` frame line |
| Nova restart or power loss | history lost; new `boot` → `restarted`; `rapi_console` off; sessions gone; a console `$FD` stays (R4); other console sets are re-applied or kept as in D6 |
| Last installer session ends | `rapi_console` cleared and logged |
| Controller reboot during a console command | `link_lost` (or `ok` for `$FR`); the link's `$AB` path runs first |
| Link down | 409 `link_not_ready` |
| Target stale (comms-loss path) | every console set refused `stale`; reads allowed |
| Control task stalled | requests are dropped once past `send_by_ms`; 504 `outcome_unknown` only after the send deadline plus the reply bound; never a send after a 504 |
| Console flood | one pending (503 `busy`), ≤ 1 exchange/s, idle slots only; run-state commands ≤ 1 per 60 s from the send |
| Factory reset in progress | sets refused 503 `busy`; reads allowed; toggle cleared when the reset is accepted |
| Fault state | `$FS $FE $FD $FR` refused `fault` |
| State changed between acceptance and send | every guard re-checked when the link picks the command |
| Hostile input | total parser, fuzzed; body ≤ 1024 B; command ≤ 32 B; refusals before the link; only canonical or first-token text logged |
| `rapi_console` turned off with a command pending | that command completes; later ones refused |

## Risks / Trade-offs
- [The log is readable by anyone on the LAN, and from the internet behind an unauthenticated proxy] → hard secret rule (D7), target filter and escaping (D3). Residual: a future careless log of a raw buffer under an unscanned name, caught only by review.
- [Console sets act behind the resolver] → D5 guards re-checked at send, D6 residuals R1–R9; `safety-reviewer` gates 0.2, 2.7 and 6.2.
- [A console exchange adds up to one exchange of delay to link work] → link work first, 1000 ms gap, one attempt (D5).
- [Catalogue from the v9 source; v8.2 `$AT` after commands and its handlers unread; the time to `$AB` after `$FR` unknown] → task 1.2 (done: same code in v8.2 and v9, `$AB` about 4.5–9 s after `$FR` from the source, Context); the `$SC` reply observation removes the `$AT` dependency for R1; `$FR` allows `unconfirmed`.
- [The simulator's vflags collide; its `$FR` may not emit `$AB`] → relay-flag guards at L1 and L3; the relay's `reboot` stands in.
- [picoserve chunked responses unverified] → `Connection: close` fallback (D2).
- [Single-core build] → D5 "Single core"; task 5.3 runs there too.

## Migration Plan
Additive. No stored data, no record change. Rollback is the previous image. Groups 1–3 (host) can land before m1-firmware-integration group 5; group 4 needs its HTTP binding (5.1, 5.5) and the logger.

## Owner decisions (2026-12-10)
- **Q1 `rapi_console` lifetime:** runtime only, lost at every restart, panic or OTA; not stored, no config record (D4). Coordinator, after review: also cleared on factory reset, PIN change and when the last installer session ends; every change logged. No timeout on top.
- **Q2 commands:** reads plus bounded non-forbidden sets, each typed; forbidden always refused; `$SC` capped at the installer maximum; `$SY`/`$SV` refused `managed`; Nova's re-apply shown (D1, D5, D6). Coordinator, after review: the fault refusal (required by safety review 0.2) and the 60 s spacing counted from the send are kept; `$FD` is refused while charging; a console `$FE` respects the charger's minimum off time. Design choices: `V` required; no persistent set; every set refused with a stale target; `$FE` needs the observed capacity ≤ the current Nova applied.
- **Q3 `$FR`:** allowed only without a charge in progress (D5), also refused in a fault state and within 60 s of another console run-state command; `ok` on `$AB` within 10000 ms, else `unconfirmed`.
- **Q4 reading:** open on the LAN at `/api/v1/console`; commands stay installer-only (D4); secret rule hardened (D3, D7).

## Open Questions
- Whether the picoserve binding exposes the peer address (D7) and offers chunked responses (D2); each has a fallback.
- Whether OpenEVSE_Emulator's `$FR` emits `$AB` (task 5.3).
- Exact costs and the time to `$AB` on the bench (tasks 4.3, 5.3, 6.3).
