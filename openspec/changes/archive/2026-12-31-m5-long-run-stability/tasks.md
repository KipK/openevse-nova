# Tasks

> Withdrawn by the owner on 2026-12-31, nothing of it was built: the test charger has run Nova for several days without a problem (owner; the image was updated in between, so no single run of 24 h was measured). The manual soaks of `tests/l2/` stay as they are.

## 0. Evidence before implementation

- [ ] 0.1 [L2] On the integrated HTTP inputs and reader guard, probe one interruption of each kind with existing fixtures. Record guest timing precision, available counters, comparable heap samples between reports, connection counts, pulse timing precision, timeout and log volume estimates for an hour in D2. Verify that trial evidence is clearly labelled.
- [ ] 0.2 A fresh architect checks the design and scenarios against the probe and current budgets. Then obtain a safety review of the charging oracles and isolation of stimuli. Record resolutions before implementation.

## 1. Host workload and evidence

- [ ] 1.1 [L1] Implement D1 in the existing charger harness. Assert seven distinct slots, pauses, recoveries and unplugs, with no start outside the slots. Verify with the affected evse-core tests.
- [ ] 1.2 [L1] Define the D4 case manifest and collect results in per-run directories. Document the schema and prove a complete synthetic result passes. Check sanitized output with sentinel credentials, a badge ID and backup content.
- [ ] 1.3 [L1] Test the checker with a short trial, missing layout, wrong digest or revision, skipped or duplicate case, interrupted collection, reset before the last sample, stale retry and missing owner report. Verify the expected level and verdict for each.
- [ ] 1.4 [L1] Document manual invocation in tests/l2/README.md. Run tests/l2/check-no-soak.sh on the tree and on a negative fixture. Verify the latter fails and the ordinary collection skips long tests.

## 2. Continuous workload

- [ ] 2.1 [L2] Drive the D2 fixture, alternating faults and stream replacement. In a labelled two-cycle trial, show both stimuli, a fresh broker publication and two new streams receiving state.
- [ ] 2.2 [L1] Test the trace checker with early resume, late stop, stale replay, a target above the user limit, a missing pulse, a stuck turn, a clock interval crossing a bound, heap decline, both resource boundaries and an unexplained write. Verify the first affected interval survives.
- [ ] 2.3 [L2] Connect the checker to the chain and document the clocks and teardown. Cancel a trial, verify the broker, emulator and senders exit and the partial report cannot pass.
- [ ] 2.4 [L1] Document the exact case list and the separate owner checklist. Check the manifest against pytest collection including the HTTP soak and both isolation layouts. Record independent code reviews of groups 1 and 2 and a safety review of the charging checks. Resolve high findings.

## 3. Integrated candidate

Use one revision including m3-http-inputs, m4-reader-bus-guard, m4-physical-recovery and m5-config-backup-restore. Reuse matching evidence. Keep long L2 runs local and manual.

- [ ] 3.1 [L1] Record the candidate revision, tool versions, fixture profile and digests for every image used. Confirm the host week passes on this revision.
- [ ] 3.2 [L2] Run the continuous hour. Verify 12 completed cycles without a reset, all D2 bounds, memory series and write counts.
- [ ] 3.3 [L2] Run the full isolation and pause floods and stream heap check. Record the layout, timing, heartbeat and heap figures for each.
- [ ] 3.4 [L2] Run both MQTT floods and the full MQTT readings and HTTP reports soaks. Record durations, broker recoveries and write checks.
- [ ] 3.5 [L2] Run churn on both layouts and the erase storm. Record their full durations, RAPI gaps and outcomes.
- [ ] 3.6 [L2] Run wear separately. Verify at least 1000 actual stores, erase ratio, collection, call count and Off latency against test_flash_churn.py.
- [ ] 3.7 [L2] Check the candidate report against all required rows. Link the reader guard, physical recovery and restore results outside the continuous run. Record failures with sanitized evidence and open a separate change for each confirmed defect.

## 4. Owner observation on a test charger without a vehicle

- [ ] 4.1 [L3] Owner starts passive logging on the classic ESP32 test charger. Record date, revision, controller version, station and MQTT connection, responsive reader, uptime and at least 73728 B free after startup.
- [ ] 4.2 [L3] Owner observes one station outage and a separate 30 s broker outage on the test network. Record reconnect times, including MQTT within 60 s of broker return, without a restart.
- [ ] 4.3 [L3] After 24 h, owner reports elapsed time, uninterrupted uptime, connection status, reader response and any warnings. Attach the dated verdict separately from L1 and L2.

## Workflow follow-up

- At archive, update the README roadmap with the levels actually reached and link the endurance runbook.
