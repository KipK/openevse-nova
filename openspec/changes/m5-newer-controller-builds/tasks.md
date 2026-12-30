## 1. Implementation

- [x] 1.1 The version number decides, not the suffix; tests for `9.4.3.core.lcd`, `10.0.0`, other texts after the numbers and unreadable versions. Check: `cargo test -p rapi` [L1]
- [x] 1.2 The current put back is bounded by the maximum just written; the simulated controller takes `$SC <n> V` as 9.4.3 does for a 9.4 version, in the random sequences too. Check: `scenario_maximum_lowered`, which fails without the bound [L1]
- [x] 1.3 Review by `safety-reviewer`, 2026-12-30: 1.2 and the wider version format come from it, with a test for 7.1.3 and two corrections of the proposal
- [ ] 1.4 `tools/check.sh`: every area [L1, L2]

## 2. On the charger (owner)

- [ ] 2.1 The owner's charger with `9.4.3.core.lcd`: the eight checks are shown on, each with its switch [L3]

## Seen in 9.4.3, not changed

- The cable rating depends on one reading at `$SC <n> V`; 9.0.0 also kept the last rating. The change of state from B to C applies it again.
- The controller frees a stuck relay by itself for up to 18 s without answering: Nova shows the link down, then syncs again.

## Safety self-check

- Who bounds the current: Nova's own minimum, with the saved maximum read by `$GC`; the put-back frame, by the target, the permitted current, the last current read and the maximum just written.
- Lost reply: the bound is set before the resync, answered or not; tested for both.
- Restart of the controller: clears the put-back, unchanged.
- Unknown version: reads as before.
- Simulated controller: 9.4 is modelled in the L1 tests. The relay of the L2 tests still acts as 9.0.0.
- Not covered: behaviour on real hardware, left to 2.1.
