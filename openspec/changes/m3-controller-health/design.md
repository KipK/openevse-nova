## Context

The codec already decodes `$GF` and the link already reads the disabled checks (`disabled_safety_checks`), but nothing polls the first, and the second only feeds an event that the web UI ignores.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$GF` answers three hexadecimal counts, on 8.2 and 9.0 | `rapi_proc.cpp`, `case 'F'` of the get commands |
| F2 | While charging, from 65.0 °C the controller applies half of its configured maximum, from 68.0 °C a quarter (6 A at least). It goes back to its maximum at 62.0 °C (60.0 °C for the infrared sensor) | `J1772EvseController.cpp`, `TEMPERATURE_THROTTLING` |
| F3 | These values ignore what Nova asked for. With a maximum of 24 A, a charge that Nova holds at 6 A goes **up** to 12 A at 65.0 °C, and a charge held at 16 A goes to 24 A after cooling | same |
| F4 | During F2, `$SC` above the current applied is refused with that current; `$SC` below it is accepted | `rapi_proc.cpp`, `case 'C'` |
| F5 | Nova already lowers any observed current above its target, and reads `$GC` every 5 s with a vehicle: F3 lasts about 5 s at most | `rapi-link` |
| F6 | At 71.0 °C the controller stops with fault 0x0A | `TEMPERATURE_AMBIENT_PANIC` |
| F7 | Missing grounds can be counted at a power cut on some boards before the controller firmware of February 2026 | controller changelog |
| F8 | The test charger reports `D9.0.0.legacy`. `Variant::parse` expects a number first, so the variant is unknown: the flags are read with the v9 table, but the cable detection always counts as inactive and an "untested controller" event is emitted | `typed.rs`, `variant.rs`; `GET /info`, 2026-12-26 |

F2 to F6 come from reading the source, not from a hot controller.

## Goals / Non-Goals

**Goals:** say what the controller does. **Non-Goals:** change what it does; shorten the 5 s of F5.

## Decisions

### D1 The controller keeps the thermal protection
No threshold and no cap in Nova (owner). Two regulations on the same current could work against each other, and the controller's works without Nova.

### D2 The current read is the evidence, the temperature names the cause
The controller has no "throttled" flag in RAPI. A current below everything that Nova knows of, on a controller above 60.0 °C, is F2. 60.0 °C is the lowest of the restore thresholds, so the report holds over the whole hysteresis. The rule is a pure function in `evse-core`, with no memory. A `$GC` counts only if it was asked after the last `$SC` was answered. The comparison uses the current Nova asked for, not the one in the reply: during F2 the reply itself carries the lowered current (F4).

### D3 Health in `info`, reduction in the state
Counters and checks change rarely; the state is sent every few seconds and its buffer is bounded (3264 bytes). The reduction belongs with the limits.

### D4 Not a cap
`limits.caps` has the rule "the minimum equals the permitted current". The reduction is not decided by Nova, so it stays out of it.

### D5 One prefix accepted, not any
Only `D` is known, from the build files of the controller. The text shown stays as received. The fix comes in this change because the next ones decide by the generation.

## Failure modes

| Failure | Result |
|---|---|
| Link down, stall | no reduction reported; health keeps the last values, the link state is shown beside them |
| Controller reboot | values read again in the resync |
| `$GF` lost or refused | last counts, or none; no effect on the link state beyond the rules of any poll |
| `$GP` stale | no reduction reported: a low current without its reason, as today |
| Low current for another reason on a warm controller | wrong reason shown, no effect on the charge |

## Risks / Trade-offs

- [A count that worries for nothing (F7)] → the guide says what a missing ground count means and when to call an electrician.
- [State buffer] → its size test covers the new members.
