# Tasks

## 0. Evidence before implementation

- [ ] 0.1 [L1] On merged HTTP input and reader branches, bound the largest escaped version 1 file and peak workspace. Measure baseline ESP32 flash, stack and heap budgets. Record the figures and reconcile the proposed 8192 B bound with the evidence.
- [ ] 0.2 [L1] Probe a pending installer envelope against the prior reader, current map and before-mark assertions. Record proof of a closed gate at initial boot on the prior image, the limits of manual downgrade, preserved circuit identity and room for every merged record.
- [ ] 0.3 [L1] Trace command queues, config snapshots, source intake and reset admission with both P1 designs. Document the single handoff and every path that could overwrite an accepted restore.
- [ ] 0.4 Fold probe results into D1–D4, reconcile the HTTP input route delta, then obtain independent architect and safety reviews in that order. Record resolutions and close blocking findings.

## 1. File and contract

- [ ] 1.1 [L1] Define OpenAPI shapes, reasons and examples for both routes. Verify API checks and round-trip fixtures with maximum schedules, topics and mixed sources.
- [ ] 1.2 [L1] Implement the closed projection and consistent saved snapshot. Test I2 with distinct sentinel secrets, excluded fields, concurrent stores and failed saves.
- [ ] 1.3 [L1] Implement strict bounded decoding and cross-resource validation. Property-test arbitrary bytes, duplicates, versions, circuit conflicts and invalid final fields with zero writes.
- [ ] 1.4 [L1] Register both routes on Access. Test I1 with every page open, both interfaces, Host, Origin, missing, expired and input tokens, and session loss before admission.

## 2. Storage and recovery

- [ ] 2.1 [L1] Implement marker encoding and boot recovery. Verify earlier formats, integrity failure, unconfirmed-image refusal and no rewrite on ordinary boot.
- [ ] 2.2 [L1] Implement ordered restore and final commit. Inject power loss and write failures at each step including compaction. Check I2 and I3 on every recovered map.
- [ ] 2.3 [L1] Reboot at every interrupted prefix. Verify ordinary commissioning cannot replace a recognized marker, then test full retries and authorized reset. Assert unchanged target circuit checks, Off and the original credential policy until reset.
- [ ] 2.4 [L1] Implement exclusive admission and command fencing. Test I4 and I5 with queued mode changes, stale snapshots, competing OTA, both resets, restart and cancelled requests.

## 3. Firmware

- [ ] 3.1 [L2] Bound transfer workspace and release it on errors. Verify slow senders, simultaneous downloads, 413 limits, route guards and ordinary HTTP availability.
- [ ] 3.2 [L2] Connect the control hold, flash owner and restart. Verify refusal while plugged, stale or not durably Off, pre-upload readings, a cut link and a controller reboot during writes. Check resync stays in Off and no automatic start follows success.
- [ ] 3.3 [L2] Exercise interrupted boot, busy conflicts, incomplete bodies, observed cancellation, lost response and retry. Verify actual storage and recovery via the API, including correct reset and claim behavior.
- [ ] 3.4 [L2] Restore mixed sources, verify no old readings survive, then check new MQTT and HTTP data, configured power limit, fallback, credentials and badge rules after restart.

## 4. UI and integration

- [ ] 4.1 [L1] Add Access download, local review and confirmation. Browser-test both locales, hostile strings, source warnings, concurrent settings edits, cancellation, lock and navigation.
- [ ] 4.2 [L1] Add errors and recovery. Test unknown outcome, no replay, interrupted review, reboot and login. Check both guides for omissions, trusted-network advice, recovery steps and manual downgrade restrictions.
- [ ] 4.3 [L1] Run affected Rust and UI checks, rebuild assets, report UI size and verify the 131072 B gzip gate. Map each scenario to a passing test.
- [ ] 4.4 [L2] Verify release ESP32 and test ESP32-S3 builds including the 1422864 B release gate. Record size, stack, heap and connection margins under maximum file load.
- [ ] 4.5 Record code and safety reviews per relevant group. Check I1–I5 against the evidence and close high findings before merge.

## 5. Owner hardware checks

- [ ] 5.1 [L3] On the unplugged test charger, export, change a setting, restore and re-read. Record image, board, resulting Off, correct settings, preserved login and working reader.
- [ ] 5.2 [L3] Verify the target input automation, actual source units and load-shedding fallback before normal use. Record observed values and behavior on sender loss.

## Archive

Once the HTTP-input delta is synced, verify its token-only exception survives the merge. Update README, image figures and roadmap in the archive commit.
