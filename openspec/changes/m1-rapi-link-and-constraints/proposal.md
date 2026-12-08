# Proposal

## Why

The M0 codec encodes and decodes frames, but nothing owns the controller link yet (timeouts, `$AB` recovery, heartbeat, reconciliation of the commanded current), and no single place decides the charging current. Both are the safety core of M1 (plan M1 items 1–3 and 10); API, UI, energy management and OCPP build on them. Both are host-testable, independent of the pending runtime choice.

## What Changes

- Add a sans-IO RAPI link state machine (`rapi::link`): one command in flight, timeout and bounded retry with a fresh sequence id, link health, resync after `$AB` / Nova start / link recovery, heartbeat, polling, and level-triggered reconciliation of a desired target (current + run/pause). The runtime only moves bytes and timer ticks.
- Close the M0 safety-review follow-ups: a missed heartbeat is cleared with `$SY <i> 6`, never `$SY 165`; `$FF` only after reading `$GE` and only on a real change; EEPROM-writing commands are never retried blindly; `$AB` fails the in-flight command.
- Release the boot lock (`$SB`) only after heartbeat, voltage, current and run state are applied.
- Add a new `evse-core` crate with the constraint resolver: caps min-combined, gates AND-ed, per-source freshness, binding source and closed-gate reasons, conversion to a controller target (whole amps, floor, pause below 6 A).

## Capabilities

### New Capabilities
- `rapi-link`: lifecycle of the controller link: request serialisation, retries, resync, heartbeat, polling, target reconciliation, variant handling, link health.
- `charge-constraints`: the permitted current and run/pause decision from all caps and gates, with freshness rules and a limiting reason.

### Modified Capabilities
None. `rapi-protocol` (still in `m0-foundations`) is used, not changed.

## Out of scope

- HTTP/WS API, web UI, MQTT, Home Assistant, LCD.
- NVS/config storage, PIN and installer authentication, and the `InstallerCommand` type that replaces the `installer` cargo feature (lands with the auth change, design D9).
- Modes beyond Off, schedules, RFID, Boost, solar and shedding (later resolver sources).
- Persisting a temporary user limit across reboot (plan M1 item 5).
- Firmware integration on either runtime. A host-side run against OpenEVSE_Emulator is included; firmware L2 is a follow-up.
- Any controller firmware change.

## Safety impact

This change decides every current Nova commands and every normal-path RAPI write.

- The commanded current never exceeds an active cap, including during resync (current applied before boot-lock release) and after a missed heartbeat (no raise to the EEPROM maximum).
- Stale inputs are replaced by their safe value and never raise the current.
- If Nova cannot confirm the link, or its control loop stops refreshing the target, it stops heartbeat pulses so the controller falls back to 6 A (decision D5).
- `$FF` writes are read-verified to spare controller EEPROM.
- Proven at L1; controller-dependent claims (boot-lock ordering, `$SY` reconfiguration, retry buffering) need L3. `safety-reviewer` must approve the design before implementation and the diff before archive.

## Impact

- `crates/rapi`: new `link` module (no allocator, `heapless`). No codec API change.
- New `crates/evse-core` (`no_std`). No new third-party dependencies.
