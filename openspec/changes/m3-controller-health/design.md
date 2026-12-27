## Context

The codec already decodes `$GF` and the link already reads the disabled checks (`disabled_safety_checks`), but nothing polls the first, and the second only feeds an event that the web UI ignores.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$GF` answers three hexadecimal counts, on 8.2 and 9.0. They saturate at 254 (8.2) and 253 (9.0) | `rapi_proc.cpp`, `case 'F'` of the get commands |
| F2 | While charging, from 65.0 °C the controller applies half of its maximum (cable included), from 68.0 °C a quarter, 6 A at least. It goes back to half at 65.0 °C and to its maximum at 62.0 °C. The infrared sensor has its own thresholds, 60.0 °C for the return | `J1772EvseController.cpp`, `TEMPERATURE_THROTTLING`, same on 8.2 and 9.0 |
| F3 | These values ignore what Nova asked for. With a maximum of 24 A, a charge that Nova holds at 6 A goes **up** to 12 A at 65.0 °C, and a charge held at 16 A goes to 24 A after cooling | same |
| F4 | During F2, `$SC` above the current applied is refused with that current; `$SC` below it is accepted | `rapi_proc.cpp`, `case 'C'` |
| F5 | The controller announces every change of current with `$AT`, and Nova lowers any current above its target: F3 is corrected at once, or at the next `$GC` (5 s) if that `$AT` is lost | `rapi_proc.cpp`; `rapi-link` |
| F6 | At 71.0 °C by default the controller stops with fault 0x0A | `TEMPERATURE_AMBIENT_PANIC`; a setting on 9.0 |
| F7 | Missing grounds can be counted at a power cut on some boards before the controller firmware of February 2026 | controller changelog |
| F8 | 9.0 builds count a missing ground only after 2 s in the fault | `NO_GND_RECORD_DELAY` |
| F9 | The boot lock is on unless the setting `$FF L 0` was stored: an ordinary 9.x charger gives no warning. The test charger has it off | `J1772EvseController.cpp`; `$GE`, 2026-12-27 |

F2 to F6 come from reading the source, not from a hot controller.

## Goals / Non-Goals

**Goals:** say what the controller does. **Non-Goals:** change what it does; shorten the 5 s of F5.

## Decisions

### D1 The controller keeps the thermal protection
No threshold and no cap in Nova (owner). Two regulations on the same current could work against each other, and the controller's works without Nova.

### D2 The answers of the controller are the evidence, the temperature names the cause
The controller has no "throttled" flag in RAPI. A current applied below what Nova got an answer for, and below the controller maximum, on a controller above its restore temperature, is F2. The snapshot gives the first value from `BootState::current_applied_for`: it is set by `$OK` and by `$NK <amps>`, and cleared by a failure, a reboot and a heartbeat clear, so an `$SC` in flight neither raises nor hides a report. Field 4 of `$GC` already includes the cable. The rule is a pure function in `evse-core`, with no memory. Throttling starts above 65.0 °C and the rule needs 62.0 °C, so the ordinary 30 s poll of `$GP` is enough; staleness is that of `temperature_dc`.

### D3 Health in `info`, reduction in the state
Counters and checks change rarely; the state is sent every few seconds. The reduction belongs with the limits. Health lives in the boxed holder of `controller_info`, not in `ChargerState`, which every stream slot copies; the reduction is an `Option<u8>` in amps there.

The widest state is 3,258 B in a buffer of 3,264 B, and an overflow silences the stream. The new member and warnings add about 74 B: `STATE_BUF` goes to 3,344 B, and every figure derived from it follows (frame buffer, HTTP cache headroom, heap reserve, `tests/l2/test_stream_heap.py`).

### D4 Not a cap
`limits.caps` has the rule "the minimum equals the permitted current". The reduction is not decided by Nova, so it stays out of it.

### D5 `$GF` is a poll that cannot hold the link
It is a `Poll`, not a resync `Step`: a step refused twice could end as an unsupported controller. A failed `$GF` moves its due time to its next period, so other answers come between two attempts and `consecutive_failures` starts again. The reading after a fault has its own due time, set at the first entry and cleared only when its `$GF` is sent: neither the resync nor the answer to an earlier `$GF` may move it. Only an earlier `$GF` that fails does, to one `$GG` period later at least: a `$GG` is then always due before it, even one that is lost and sent again, and two unanswered `$GF` never follow each other.

### D6 On only when it is known
A disabled flag is certain; its absence is not. `9.0.0.noWIFI` is built without the boot lock, and an unknown version is read with the nearest table. Hence "not reported" in the spec. The flags are read with the version they came from: after a controller update, `$GV` is answered before `$GE`. `variant::disabled_safety_checks` keeps every check: only `report_disabled_safety_checks` and the lasting warning leave the GFCI self-test out.

### D7 The report cannot reach a command
The rule runs only where the charger publishes its state, after the resolver, and nothing reads its result back. `current_applied_for` is copied into the snapshot when it is read, not at each place that changes it.

## Failure modes

| Failure | Result |
|---|---|
| Link down, stall | no reduction reported; health keeps the last values, the link state is shown beside them |
| Controller reboot | values read again in the resync |
| `$GF` refused | last counts, or none; asked again at the next poll |
| `$GF` not answered | one failure, asked again at the next poll: alone, it never takes the link down (D5) |
| `$GP` stale, or core stalled | no reduction reported: a low current without its reason, as today |
| Low current for another reason on a warm controller (6 A after a missed heartbeat, cable just plugged in) | wrong reason shown until the next answer, no effect on the charge |

## Risks / Trade-offs

- [A count that worries for nothing (F7)] → the guide says what a missing ground count means and when to call an electrician.
- [State buffer, RAM] → D3; the size test covers the new members, the heap test runs in the emulated chain.
- [A charger with its boot lock off warns all the time] → wanted: it can charge at its stored maximum before Nova speaks. `m3-controller-installer-tools` gives the control that turns the lock on.
