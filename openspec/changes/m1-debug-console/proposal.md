# Proposal

## Why

On the real board Nova's log goes out on UART2/GPIO16, which needs a serial adapter; the USB bridge sees only the RAPI line (m1-firmware-integration design, Context "Board fact"). So on a bench unit nothing Nova prints is visible without opening the box, and agents cannot watch or probe the controller link while they test. The owner asked (2026-12-09) for an HTTP endpoint that shows the controller serial traffic and the firmware log, with RAPI command sending as an installer option, off by default; the owner settled the open questions on 2026-12-10.

## What Changes

- A **debug console** in every image (not only `test-hooks`): one 4 KiB RAM ring of recent log lines, fed by the existing logger. Every RAPI frame Nova sends and every line it receives (polls, replies, `$AT`, `$AB`, junk) is already a log record (`rapi: <ms> TX|RX <escaped>`), so the ring carries the RAPI traffic with timestamps and direction, interleaved with the firmware log.
- **Reading is open on the local network** (owner decision 2026-12-10, as upstream): `GET /api/v1/console?after=<cursor>&boot=<id>`, user level behind the API guard. The client polls (UI every 1 s); overwritten lines are reported as dropped bytes. No WebSocket: polling holds none of the 3 WebSocket slots.
- **No secret ever in the console** (hard requirement): typed redaction, a call-site scan test, L1 and L2 greps. SSIDs, MAC addresses, IPs, hostname and versions may appear.
- **Controller commands, installer session only, behind the runtime-only toggle `rapi_console`** (off after every restart, never stored; owner decision 2026-12-10): `POST /api/v1/installer/console/rapi {command}`. Each command is parsed into a typed `rapi::ConsoleCommand`, never raw bytes: the 22 `$G` reads, `$SC <amps> V` (at most the installer maximum in force; `V` required), `$FS`, `$FE`, `$FD`, `$FR` (only when no charge is in progress), `$FP`, `$FB`. Forbidden commands, link-owned commands (`$SY`, `$SV`, `$SB`, `$FF`) and settings Nova does not manage are always refused, with a reason. Run-state commands are refused in a fault state, during a factory reset, and within 60 s of the previous one.
- Commands go through the link manager like its own polls: never ahead of due link work, one at a time, at most one console exchange per second, once. The answer says what Nova does next (restores, keeps, or does not undo), and the console shows Nova's re-apply frame when it is sent.
- `PUT /api/v1/installer/console {rapi_console}` switches the toggle.
- The `test-hooks` route `GET /debug/log` (m1-firmware-integration D13) reads the same ring instead of a separate 8 KB test-only ring.
- OpenAPI: the three operations, additive to v1. Web UI: a console view in the developer zone of the Web UI v1 (plan M1 item 8).
- No CLI on the Wi-Fi module's serial console and no runtime log-level setting (design D8).

## Capabilities

### New Capabilities
- `debug-console`: the view of the firmware log and controller traffic over HTTP, its history and loss reporting, the secrets it must never show, the opt-in installer commands to the controller, what can never be sent through it, how it stays under the installer maximum, how it shares the link, and how Nova's re-apply is shown.

### Modified Capabilities
None in `openspec/specs/` (empty). Consumed as written: `rapi-link` (the link gains one console exchange kind and guards, specified in `debug-console`; its own decisions are unchanged), `api-auth` (installer sessions), `local-api` (guard, error format, factory-reset latch), `http-server` (time bounds), `firmware-runtime` (cross-references added to m1-firmware-integration D1, D13, D14, task 5.2 and its hook requirement).

## Impact

- `crates/rapi`: `ConsoleCommand` (typed variants, total parser, refusal classes) and the console exchange in the link (submit, schedule, guards, outcome, re-apply tagging). Safety path.
- `crates/evse-core`: `Charger` forwards console commands with its installer maximum and the reset latch.
- `crates/api`: the log ring and cursor, three routes, DTOs, the `rapi_console` flag, error codes `console_disabled`, `link_not_ready`, `command_refused`; a host test scanning log call sites for secrets.
- `firmware/esp32`: the logger writes into the ring; a depth-1 console mailbox between the cores; HTTP binding.
- `api/openapi.yaml`, `ui/` (developer zone), `tests/l2/`.
- Budgets (estimates): about +6 KiB static RAM in release images (test images save 2 KiB), +8–16 KB of image, no held connection.

## Out of scope

- Persistent controller writes from the console (EEPROM settings, `InstallerCommand`): a separate installer-tool change.
- RAPI over MQTT (upstream `rapi/in/#`) or any unauthenticated command path; a serial CLI; log persistence; runtime log levels; log streaming over WebSocket.
- TLS, OCPP, TFT (post-v1). Nothing here blocks them: the console is plain HTTP routes and works unchanged over HTTPS; OCPP may log its frames into the same ring later, under the same secret rule.

## Safety impact

Touches RAPI (new exchanges on the core-1 safety path, including state-changing ones) and authorization (an installer route that reaches the controller; a log readable on the LAN). Failure behaviour: no console command can exceed the installer maximum, write the controller's EEPROM, touch the heartbeat or clear a fault. Nova restores a console current above its target and a resume against a pause within about 1–2 s; it keeps the safe-direction states (lower current, sleep, disable). The accepted residuals are listed in design D6: R1 a short time above the effective cap, R2 one short relay close against a pause, R3 the 60 s dwell skipped once a minute at most, R4 a disabled controller until an installer recovers it. A console exchange delays link work by at most one exchange, and core 1 never waits on a reader. Design and diffs go to `safety-reviewer` (tasks 0.2, 2.6, 6.2).
