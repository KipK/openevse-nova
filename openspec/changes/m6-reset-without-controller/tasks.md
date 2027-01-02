# Tasks

## 1. The rule

- [x] 1.1 `Snapshot::heard`, `BoardReset` on a board alone, glue (D1, D2) [L1]
- [x] 1.2 Emulator: the gesture on a unit without controller erases it, with the restart as a new unit [L2]
  - Passed before the correction of 1.4; not run again after it, by the owner's decision (seen on a board). The nightly
    series runs it
- [x] 1.3 Guides in the twelve languages
- [x] 1.4 Code and safety review, 2027-01-02: a controller that only answered errors counted as absent; corrected, every
  received line counts now

## 2. On a board

- [x] 2.1 [L3] Owner: erase a dev board without controller with its button
  - 2027-01-02, owner: works, with a local image built at 15:00, before the correction of 1.4 (any received line counts as
    a controller). On a silent line both rules decide the same; to see once more with the published image
