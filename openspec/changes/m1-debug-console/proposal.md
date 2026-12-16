# Proposal

## Why

On the real board Nova's log goes out on UART2/GPIO16, which needs a serial adapter; the USB bridge sees only the RAPI line (m1-firmware-integration design, Context "Board fact"). So on a bench unit nothing Nova prints is visible without opening the box, and agents cannot watch or probe the controller link while they test. The owner asked (2026-12-09) for an HTTP endpoint that shows the controller serial traffic and the firmware log, with RAPI command sending as an installer option, off by default; the owner settled the open questions on 2026-12-10.

## What Changes

- A **debug console** in every image (not only `test-hooks`): one 4 KiB RAM ring of recent log lines, fed by the existing logger. Every RAPI frame Nova sends and every line it receives (polls, replies, `$AT`, `$AB`, junk) is already a log record (`rapi: <ms> TX|RX <escaped>`), so the ring carries the RAPI traffic with timestamps and direction, interleaved with the firmware log.
- **Reading is open on the local network** (owner decision 2026-12-10, as upstream): a console subscription on the event stream `/api/v1/events` (`m1-web-ui` D16, option A), user level, after the stream's Host and Origin checks and with no credential. The client sends one subscription frame, with a cursor if it has one; Nova pushes whole lines in console messages, at most one per 500 ms per client and never ahead of a state message; overwritten lines are reported as dropped bytes. There is no read route of its own and no second WebSocket: a subscription uses the stream slot the page already holds (4 shared slots, `m1-web-ui` D19). Transport revised by `m1-web-ui` D18 (task 11.1, 2026-12-16).
- **No secret ever in the console** (hard requirement): typed redaction, a call-site scan test, L1 and L2 greps. Only Nova's own records (plus warnings of other components) enter the ring, each escaped to one printable line, so no logged value can fake a frame line. SSIDs, MAC addresses, IPs, hostname, versions and LCD texts may appear.
- **Controller commands, installer session only, behind the runtime-only toggle `rapi_console`** (off after every restart, never stored, owner decision 2026-12-10; also cleared on factory reset, PIN change and when the last installer session ends): `POST /api/v1/installer/console/rapi {command}`. Each command is parsed into a typed `rapi::ConsoleCommand`, never raw bytes: the 22 `$G` reads, `$SC <amps> V` (at most the installer maximum in force; `V` required), `$FS`, `$FE` (not within the charger's minimum off time, and only at a controller current setting no higher than what Nova applied and every cap in force), `$FD` and `$FR` (only when no charge is in progress), `$FP`, `$FB`. Forbidden commands, link-owned commands (`$SY`, `$SV`, `$SB`, `$FF`) and settings Nova does not manage are always refused, with a reason. Every set is refused while Nova's target is stale (comms-loss fallback in force) and during a factory reset; run-state commands are refused in a fault state and within 60 s of the previous one sent. Every guard is checked again when the link is about to send.
- Commands go through the link manager like its own polls: never ahead of due link work, one at a time, at most one console exchange per second, once, and never after the sender was answered 504. The answer says what Nova does next (restores, keeps, or does not undo), and the console shows Nova's re-apply frame when it is sent.
- `PUT /api/v1/installer/console {rapi_console}` switches the toggle.
- The `test-hooks` route `GET /debug/log` (m1-firmware-integration D13) reads the same ring instead of a separate 8 KB test-only ring.
- OpenAPI: the two installer operations, a `ConsoleMessage` variant of `WsMessage` and the subscription frame in the `/api/v1/events` description, additive to v1. Web UI: a console view in the developer zone of the Web UI v1 (plan M1 item 8).
- No CLI on the Wi-Fi module's serial console and no runtime log-level setting (design D8).

## Capabilities

### New Capabilities
- `debug-console`: the view of the firmware log and controller traffic over the event stream, its history and loss reporting, the secrets it must never show, the opt-in installer commands to the controller, what can never be sent through it, how it stays under the installer maximum, how it shares the link, and how Nova's re-apply is shown.

### Modified Capabilities
None in `openspec/specs/` (empty). Consumed as written: `rapi-link` (the link gains one console exchange kind and guards, specified in `debug-console`; its own decisions are unchanged), `api-auth` (installer sessions), `local-api` (guard, error format, factory-reset latch), `http-server` (time bounds), `firmware-runtime` (cross-references added to m1-firmware-integration D1, D13, D14, task 5.2 and its hook requirement).

## Impact

- `crates/rapi`: `ConsoleCommand` (typed variants, total parser, refusal classes) and the console exchange in the link (submit, schedule, guards, outcome, re-apply tagging). Safety path.
- `crates/evse-core`: `Charger` forwards console commands with its installer maximum, the reset latch and its minimum off time.
- `crates/api`: the log ring, writer escaping and cursor, two routes, the subscription parser and the console step of the event stream session, DTOs, the `rapi_console` flag, error codes `console_disabled`, `link_not_ready`, `command_refused`; a host test scanning log call sites for secrets.
- `firmware/esp32`: the logger filters and writes into the ring; a depth-1 console mailbox with a send deadline between the control and network tasks; the console source of the event stream session (poll order of `m1-web-ui` D16). `tests/golden/log2rapi.py`: anchored frame regex.
- Dependency: the separate fix of `crates/rapi/src/link/reconcile.rs` l.97 (stale-target capacity check).
- `api/openapi.yaml`, `ui/` (developer zone), `tests/l2/`.
- Budgets (estimates): +4 KiB static RAM (the ring), a 256 B stack piece while a console message is rendered, +6–12 KB of image, no heap per subscriber, no connection beyond the stream the client already holds.

## Out of scope

- Persistent controller writes from the console (EEPROM settings, `InstallerCommand`): a separate installer-tool change.
- RAPI over MQTT (upstream `rapi/in/#`) or any unauthenticated command path; a serial CLI; log persistence; runtime log levels.
- TLS, OCPP, TFT (post-v1). Nothing here blocks them: the console is two HTTP routes and a subscription on the event stream, and works unchanged over TLS; OCPP may log its frames into the same ring later, under the same secret rule.

## Safety impact

Touches RAPI (new exchanges on the control task's safety path, including state-changing ones) and authorization (an installer route that reaches the controller; a log readable on the LAN). Failure behaviour: no console command can exceed the installer maximum, lift the 6 A comms-loss fallback, skip the minimum off time, clear a fault, open the relay under load (`$FD`, `$FR`), write the controller's EEPROM or touch the heartbeat, and every guard holds at send time. Nova restores a console current above its target and a resume against a pause within one exchange plus about 1 s, and keeps the safe-direction states (lower current, sleep, disable when idle). Accepted residuals R1–R9 are listed in design D6. A console exchange delays link work by at most one exchange; the control task never waits on a reader; a command is never sent after a 504. Design and diffs go to `safety-reviewer` (tasks 0.2, 2.7, 6.2).
