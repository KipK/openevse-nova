# Design

## Context

### Evidence and assumptions

These are source references at proposal time. They establish the test contract and available observations. No measurements on the integrated candidate are claimed here.

| Decision input | Evidence |
| --- | --- |
| Long runs are manual. The existing switch guard also checks local shell scripts. | `tests/l2/check-no-soak.sh:1–31`, `tests/l2/README.md:439–453` |
| The host can drive a weekly schedule, and the emulator can drive a single-phase house and observe RAPI with guest clock calibration. | `crates/evse-core/tests/charger_schedule.rs:919–926`, `tests/l2/test_shedding.py:1–15,268–305` |
| Reconnect and meter loss have separate contracts. | `openspec/specs/mqtt/spec.md:20–29`, `openspec/specs/load-shedding/spec.md:239–251`, `m3-http-inputs` deltas for grid measurement and shedding |
| The test image reports counters, stack and heap. Existing tests define the comparison bounds. | `firmware/esp32/src/hooks.rs:1565–1610`, `tests/l2/test_isolation.py:336–359`, `test_stream_heap.py:73–75,103–115`, `mqtt_support.py:57` in the same suite |
| Churn, storm and wear have distinct clocks and assertions. | `tests/l2/test_flash_churn.py:43–47,241–249,310–335,638–702` |
| Startup free heap on classic ESP32 has its own bound. Loss of the real access point needs hardware. | `openspec/specs/firmware-runtime/spec.md:155–167`, `tests/l2/README.md:124` |
| The merged HTTP fixture can feed this plant, the observer can resolve timing and steady heap, and a one-hour chain fits host resources. | Unverified until probe 0.1. The durations and cycle counts here are proposed coverage, not predictions of device lifetime. |

## Goals / Non-Goals

Find cumulative regressions on one boot and preserve the first failing interval. Keep the existing shorter cases as independent controls. No production changes, new hardware hooks, automatic release job or changes to the simulator.

## Decisions

**D1. Separate clocks.** In `evse-core` tests use a fixed UTC week, an ordinary 1 h slot each day, no solar or boost, a simulated plug before it and unplug afterwards. Alternate healthy readings with one 90 s silence inside each slot. Advance virtual time over inert disconnected periods only. Step across every boundary. Compare each exercised turn to independent expectations from timestamps, configured caps and gates. A virtual week catches state carried into the next day cheaply. It provides no evidence about radio or memory.

**D2. One new L2 case.** Use the dual-core `test esp32s3` chain under `NOVA_L2_SOAK=1`. Reuse the shedding plant, broker, relay and HTTP input fixture. On a disposable image configure 230000 mV nominal, 9000 W limit, 4400 W house load, 16000 mA user limit, single phase, Normal, no other holds. Send house plus vehicle grid power every 2 s over HTTP, refresh 60 s, fallback stop. MQTT publishes state. Do not retain source readings. Start measurement after stable charging and 60 s connected.

- Run twelve contiguous 300 s guest cycles. At 30 s stop the broker for 30 s on odd cycles. At 30 s on even cycles suspend only the HTTP sender for 90 s following a confirmed report. Keep station access. At 180 s close and reopen one state stream and require fresh state in this cycle. End each cycle charging with both transports healthy.
- Use guest uptime and calibrated relay stamps. Bracket the last report by guest times. Record cap, pause frame, recovery readings and resume frame. Check 61000 ms to pause, live readings spanning at least 5000 ms, minimum off time and resume dwell per `charge-control`. No premature resume, new current target over 16000 mA or unexpected stop. Use a 30 s heartbeat. Require continuous sync and fresh control targets. Check every pulse interval at 10000 ms ± one poll slot on calibrated guest time, including pulses bracketing the first and last cycle boundaries. Check relay heartbeat expiries independently for zero increase. Require an actual post-reconnect publication, excluding replay.
- Sample cumulative counters at least every 10 s and at cycle edges without resets. Check the continuous frame log and heartbeat counter. Record heap low-water and main stack peaks against the spec. Compare free heap in like conditions at 241, 251 and 261 s of each cycle, between even-second reports, with one stream, MQTT connected and no POST in flight. Report each median and first-to-last change. Compare odd and even cycles separately. Six strictly decreasing medians in either series leave the result incomplete pending investigation and a repeat. The low-water bound remains a separate check.
- Count stores by kind and erases after setup. Account separately for scheduled energy saves. Reject unexplained settings writes or failed stores. Measure wear in its own fixture, since an active meter is allowed to write.

**D3. Independent controls.** Use the full existing pytest cases with their own clocks and layouts. Keep isolation and pause floods (300 s), both MQTT floods including their extra phases, MQTT readings (600 s), HTTP reports (600 s from `m3-http-inputs` 4.5), churn and storm (600 s each), and wear (at least 1000 actual stores under `NOVA_L2_WEAR=1`). Preserve the wear test's snapshot-based latency definition. Keep the existing stream heap check. Reference the integrated L2 results for the reader guard, physical recovery and restore separately. Their deliberate resets cannot occur inside the continuous hour. Do not combine independent boots into elapsed uptime.

**D4. Evidence.** In `tests/l2/` use a local pytest result collector and small offline checker. Document manual commands in Markdown. Collect per-case revision, profile, image digests by kind and layout, tool versions, fixture identifier, clock, duration, count, peaks, verdict and sanitized failure excerpt. Match each required case and parameter to the candidate manifest. Keep per-run files under the ignored artifact directory, with distinct run IDs. Allowlist exported fields. Never include request headers, payloads, raw logs or real device identifiers. Link the sanitized summary from tasks at verification. A trial or incomplete result cannot fill a required row. Report failure before incompleteness. Only a dated owner report can supply L3.

## Risks / Trade-offs

No new firmware write, restart or command path. All active stimuli below target an emulator owned by the test. The checklist for a real test charger is independent.

| Step | Error, cancellation or power loss | Restart, concurrency or stale input |
| --- | --- | --- |
| Prepare fixtures | Abort setup, dispose of local processes and images | Refuse a shared fixture, old summary or mismatched image |
| Feed meter, interrupt broker, reopen stream | Missing stimulus or invalid clock leaves the case incomplete. Observed device failure wins. | Fail on an unexpected reset, loss of control link, stale-input resume or replay counted as fresh |
| Churn or wear | Failed store fails the check. Interrupted host run cannot pass. | Serialize cases, reject mixed counters and unexpected boots |
| Finish report | Keep partial evidence with no pass | Reject duplicate rows and out-of-order samples. Never overwrite an earlier failure with a retry. |

A timing interval straddling a bound is inconclusive. Improve observation and repeat without widening the bound. Hardware, including a real Wi-Fi outage, remains L3. A green report covers only the workloads run.
