# Proposal

> **Closed by the owner on 2026-12-31, replaced by a short review.** Every change already had its own review, so the integrated code of `321a0212` was read once more by an independent agent, for a device on a home network: open routes, foreign web pages, sessions, input token, MQTT commands, badges, update, settings file, first setup and erase. Verdict: no finding that can be reproduced on a charger. It was a reading only: no test was run, and hostile traffic on the radio and TCP stacks and the memory left with every connection busy were not checked. The tasks below were not run and stay unticked; the `security-verification` spec is not merged. TLS and language packs add code open to the network, and are reviewed in their own changes.

## Why

Nova accepts commands over several interfaces. A passing test for one handler does not show whether the same operation has the right permissions through every other interface. Before v1 we need a repeatable way to decide if a particular build meets the access and privacy rules.

## What Changes

- Define a security review for one candidate revision. Reconcile the published interface, the implementation and independent test expectations.
- Extend host and emulator coverage where it is missing. Cover open pages, installer sessions, input tokens, WebSocket, console, MQTT, badge policy, update, backup and both reset paths.
- Produce a redacted report with reproducible results, residual risks, owners of follow-up changes and a clear release decision. Reuse prior evidence only when it applies to the candidate.

## Capabilities

### New Capabilities

- `security-verification` defines the coverage, evidence and decision required for the v1 security review.

### Modified Capabilities

None. The review checks the effective contracts on the merged tree.

## Safety impact

Authorization can affect charge permission, current, stored credentials and firmware selection. A refused operation must leave protected state and control outputs alone. Use synthetic data on host and emulated targets. A security review cannot substitute for the owner's vehicle checks.

## Out of scope

Changes to access defaults, new authentication schemes, TLS, signed firmware, testing live networks, endurance measurements and release publication. Track mismatches separately and rerun affected checks after fixes.

## Impact

`crates/api` and existing host tests, API documentation, UI tests, `tests/l2` and release review notes. No production changes or new firmware dependencies are expected. Plan against `m3-http-inputs`, `m4-reader-bus-guard`, `m4-physical-recovery` and `m5-config-backup-restore` after integration.
