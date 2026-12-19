# Proposal: m2-ota-not-while-charging

## Why

A firmware upload always ends in a restart. Today Nova accepts a Nova image in any charging state (`m1-ota` D5, owner answer Q1), so the restart can cut into a charge, and a vehicle plugged in during a multi-minute upload can start a charge that the restart then disturbs. Owner idea 2026-12-19: refuse an upload while a charge is in progress, and hold the charger paused for the whole upload so that no charge can start during it. With no charge possible during an upload, the upload's heap reserve can also be revisited, so that an upload fits beside 2 event streams with a real margin. MQTT no longer matters there, because `m2-mqtt-client` ends its session for every upload.

## What Changes

- **Refusal.** `POST /api/v1/installer/firmware` answers 409 `charge_in_progress` when a fresh reading shows the controller charging (state C), checked before the PIN and again after it. An unknown state (link down) is still accepted: an update is also the repair path of a broken link.
- **Update hold.** A Nova upload (without `confirm=foreign-image`) closes a new permission gate, `firmware_update`, from the PIN check to its end. The gate is AND-ed like every other gate. The existing pause path sends `$FS` through the single RAPI owner. No new RAPI command is added and no forbidden command is used.
  - Released on every end before the switch (refusal, client gone, stall, 300 s bound, invalid image, flash error, restored switch), by drop, and in any case 400 s after core 1 first saw it.
  - Kept from the switch to the restart.
  - Nova then resumes its own pause by the existing rules (minimum off time, resume dwell).
- **Hand-over across the restart.** A restart after a switch (the switch's own, or an installer restart after it) leaves a note in RTC memory when the controller sleeps only because of a Nova gate and Nova owns the controller button. The note names the `otadata` entry its switch wrote, so only a boot from that entry accepts it. The new image then treats that sleep as Nova's own pause, if its first reading comes within 15 s of boot, and resumes it about 30–35 s after boot. Without the note (power-on, crash, user pause, unknown state, button not owned, a note from an earlier switch) the sleep stays an external stop, as today.
- **Uploads confirmed as foreign** take no hold. Their switch keeps the no-vehicle rule, whatever image they carry.
- **Heap reserve (conditional relaxation).** An upload whose hold is proven (controller seen asleep after Nova's `$FS`) no longer reserves the 24 hot read-cache lines: it needs 49,485 B instead of 61,773 B. An Off made during such an upload is then stored within the existing low-heap bound (5000 ms) instead of 1000 ms. The restart after a switch waits like an unattended restart, so that Off is still stored before the restart. The change is gated on L2 measurements.
- **Visibility.** `closed_gates` lists `firmware_update`. A resume is answered 409 `gate_closed`. The UI names the gate and explains the 409.
- **Debug console.** During the hold, console `$FE`, `$FD` and `$FR` are refused with 409 `command_refused`, reason `firmware_update`.

## Out of scope

- Deferring the restart until a charge ends (rejected in `m1-ota` D5 option C).
- Hand-over after an unplanned reset, a power cut, or an installer restart before the switch (conservative: external stop).
- Upstream images: no hold, no hand-over.
- MQTT session handling during an upload (`m2-mqtt-client` D2/D5).
- HA update entities and OCPP `UpdateFirmware` (M3/M6). This change does not block them: they would reuse the same admission and hold.

## Capabilities

### New Capabilities
None.

### Modified Capabilities
- `firmware-update`: the refusal during a charge, the update hold, the hand-over note, the conditional heap reserve, and the Off bound during a held update. The requirement "Nova images may be installed during a charge" is removed.
- `charge-constraints`: the `firmware_update` gate.
- `charge-control`: the hold input with its bound, and a pause handed over by an update.
- `local-api`: the gate in the state, the resume refusal, and the 409 code and console reason in the contract.
- `debug-console`: console run-state commands refused during the hold.
- `web-ui`: the gate label and the refusal text.

## Impact

- Crates: `evse-core` (gate, hold, start hint), `rapi` (console refusal), `api` (admission, reserve choice, hold token, `api/openapi.yaml`), firmware glue (`upload.rs`, `control.rs`, `restart.rs`, boot), `web-ui` locales.
- L2 tests in `tests/l2/test_ota*.py` that upload during a charge are rewritten.
- `m2-mqtt-client`: its upload yield runs after this change's proof wait, and both tokens ride in the same `Upload` (design D9). Neither change blocks the other.

## Safety impact

- On the safety path: a new gate driving `$FS`/`$FE` through the existing pause logic, a new way for a fresh boot to resume a sleeping controller (the note), and the persistence bound of an Off during an update. `safety-reviewer` is mandatory on the design (task 0.6) and on the diff before archive.
- No cap changes and no new RAPI command. The hold can only pause; its release and the hand-over resume only through the existing gates, dwell and minimum off time.
