# Design

## Context

The review uses the effective spec for the candidate, including merged changes awaiting archive. This is a verification change. It adds no firmware permissions, traffic or runtime checks.

### Evidence and assumptions

Sources below are inspection anchors on `20640eac`, not test results for the future candidate.

| Fact to use | Evidence or probe |
|---|---|
| The router has companion tables on host and target. The L2 page checks reuse a host table and the suite needs an explicit switch. | `crates/api/src/route.rs:12`, `tests/l2/test_api_routes.py:1-23,38` |
| The standalone API guard uses the S3 test image and saves exchanges locally. | `tests/l2/api_guard.sh:1-21` |
| A page may stand in for a session, subject to protected exceptions. The tab keeps the installer session on reload. | `openspec/specs/api-auth/spec.md:129-198`, `web-ui/spec.md:290-300` |
| Host validation also covers upgrades. The portal has a narrow exception. | `local-api/spec.md:107-164`, `http-server/spec.md` under “The access point sends foreign hosts to the setup page” |
| OTA has an explicit open-page exception. HTTP reset requires separate confirmation. | `firmware-update/spec.md:24,342,594`, `local-api/spec.md:284` |
| Command and badge policy are independent of transport. | `mqtt-control/spec.md:51,111`, `rfid-access/spec.md:90,132,166`, `debug-console/spec.md:82,93` |
| Input authority and the two P1 features will be present. | Unverified until probe 0.1. Start with `m3-http-inputs/specs/api-auth/spec.md:22-50` and both P1 deltas. |

## Goals / Non-Goals

A maintainer should be able to reproduce a verdict without a real PIN, vehicle or broker. Preserve the existing split between the host policy in `crates/api`, device integration in `firmware/esp32` and browser behavior in `web-ui`. No new production middleware, test-only release route or duplicate authorization model.

## Decisions

### D1. One inventory per candidate

Keep a review record under `docs/reviews/` with the candidate SHA, image kind and chip, build inputs, test commands, fixture names and reviewer. For each interface record operation, state, required authority, allowed side effects, owning spec, expected result, test ID, level, observed result and disposition. Group operations only when the full membership is listed and every member is accounted for. Derive the expected side from specs and published API documents, then compare with dispatch, subscriptions and build flags. Generating both sides from the router would miss a policy mistake.

### D2. Test the boundaries

Use the existing host tables for exhaustive route membership and one representative per distinct state transition in the emulator. No Cartesian product of every state and route. Each permission class gets both outcomes where applicable, plus each explicit exception. Review these families separately.

| Surface | Required contrasts and evidence |
|---|---|
| HTTP, UI and WebSocket | Station and AP, portal vs API, allowed and rejected Host/Origin including null and absent Origin, OPTIONS, media type and length bounds, no CORS, UI script policy, event vs console subscription, release vs test diagnostics. |
| Identity and page policy | Unclaimed, claimed, recovery required, session expiry/logout/reboot, lockout and shared PIN checks, protected vs open vs reclosed pages, per-command grants and expiry. Check installer tab storage and Lock. |
| Input and backup | Installer vs input bearer, replacement/revocation during a report, no new sample after rejection. Backup stays protected even with every page open. Check exported fields, denied imports and preserved local secrets. |
| Control | Disabled and enabled MQTT commands, retained deliveries, stale readings, badge required with remote start off/on, reader unavailable, console read vs bounded commands. Check permissions, cap and gate outcomes through the existing controller observations. |
| Lifecycle | Firmware closed vs explicitly open, update while charging, foreign image confirmation and vehicle state, interrupted upload and rollback. HTTP reset vs local gesture, AP activation vs claim, competing restore/reset. |

### D3. Side effects and privacy

Observe before and after each operation with synthetic fixtures and a matching idle control where time or unrelated writes matter. Use state revisions, persisted records after reboot, broker output and controller trace as appropriate. Never treat a status code alone as proof. Use identifiable synthetic values for each secret class. Compare locally before redaction, record only the field, recipient and result. Keep raw test artifacts out of commits. Prefer existing regression tests to new tooling.

### D4. Verdict

Evaluate FAIL first, then INCOMPLETE, then PASS as defined in the spec. High impact includes unauthorized charge or installer action, secret disclosure, loss of a protection or unintended firmware selection. Open a separate change for each confirmed product defect, reference its fix and rerun affected checks. List accepted design limits separately, including trusted LAN and broker, plaintext transport, the power of open pages, physical access and unsigned local uploads. A documented policy exception is an expected result. A broken contract cannot be waived as a design limit.

## Risks / Trade-offs

| Step | Error or interruption | Power loss or restart | Concurrent or stale input |
|---|---|---|---|
| Inventory and selection | Unmapped or skipped check prevents PASS | Re-identify image and fixture | Reconcile revision before reuse |
| Exercise allowed and denied operations in isolation | Lost response requires independent readback or an incomplete result | Distinguish volatile revocation from persisted state after reboot | Check effects at commit and correlate trace to request, including link loss and token rotation |
| Collect evidence and decide | Redact findings, flag missing traces | Preserve only completed evidence with matching build identity | Discard mismatched captures and rerun affected rows |

Invariants for tests are complete inventory (1.1), no unauthorized side effects (1.2–2.4), no unintended disclosure (1.4, 2.4) and no pass from missing evidence (3.1).

## Migration Plan

Run after P1 on a named candidate. Reuse its signed-off test evidence where it covers the exact operation and build. Physical observations stay with the owner in the original changes. No storage migration or OTA rollout. A superseded report remains historical and cannot certify a newer revision.
