# Tasks

## 0. Candidate and review

- [ ] 0.1 Pin the merged candidate, both image variants and applicable spec revisions. Reconcile the four dependencies in the proposal, including any renamed routes. Check that the assumptions table names the final contracts and that missing prerequisites are listed.
- [ ] 0.2 Verify the design and deltas with a fresh architect, then a safety reviewer for authorization and charge effects. Record findings and close blockers before changing tests.

## 1. Host and browser

- [ ] 1.1 [L1] Start the D1 record. Reconcile OpenAPI, MQTT docs, UI entry points, build flags and the dispatch tables against independent expectations. Check that omitting a fixture operation is reported as a coverage gap.
- [ ] 1.2 [L1] Map existing API and grant tests to D2. Fill gaps for claim, recovery, lockout, logout, expiry, open pages and input token changes. Verify authorization at use and compare protected state before and after each refusal.
- [ ] 1.3 [L1] Cover D2 control and lifecycle decisions in existing host suites. Include stale inputs, link loss, installer grants, console guards and conflicting reset/restore. Verify permitted effects and absence of unexpected command, reading or storage changes.
- [ ] 1.4 [L1] Review the UI, API and export with synthetic secrets. Verify tab reload and Lock, one-time token display and absence of forbidden fields in stored or emitted data. Check a deliberately mislabeled fixture is flagged without printing its value.
- [ ] 1.5 [L1] Run affected format, lint, test and API checks. Record test IDs and close code and safety review findings for the group.

## 2. Emulated device

Use the S3 test image and existing L2 fixtures. Reuse matching candidate runs. Record actual test counts and skip reasons. Split new product fixes into their own changes.

- [ ] 2.1 [L2] Run the standalone API guard and relevant HTTP, route, auth and events cases. Cover AP and station, Host, Origin, OPTIONS, CORS, body limits and WebSocket admission. Check the expected response and state of each case.
- [ ] 2.2 [L2] Check MQTT command and input policy, RFID, remote start and console scenarios. Compare broker observations and controller traces with the permitted actions, including retained commands and reader loss.
- [ ] 2.3 [L2] Check OTA refusals, open Firmware, upload interruption, rollback and both reset paths at their supported test boundaries. Verify boot choice, credential state and settings after restart.
- [ ] 2.4 [L2] Check input-token replacement, refused reports, backup and restore, and a disconnected client. Verify accepted readings, stored settings and disclosure rules with synthetic fixtures. Record only redacted outcomes.

## 3. Decision

- [ ] 3.1 [L1] Exercise the D4 decision with complete, skipped, failing and superseded example reports. Verify PASS, INCOMPLETE, FAIL and invalidation respectively.
- [ ] 3.2 Complete the candidate record, including limits of emulation and links to any owner evidence used. Check each failure has a follow-up and each risk has a disposition. Obtain independent code and safety review of the evidence.
- [ ] 3.3 After fixes, reconcile the final revision and rerun affected rows at their stated levels. Verify the review passes before archiving with the README and a redacted report.

## Hardware boundary

No new L3 run in this change. Only the owner can supply L3 results for the physical gestures or real vehicle. Keep pending hardware checks visible in their owning changes.
