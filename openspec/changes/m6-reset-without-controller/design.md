# Design

## Facts

| Fact | Evidence |
|---|---|
| The link starts in `Syncing` and goes `Down` after consecutive failures; then only a `$GV` probe is sent, and its reply starts a resync | `crates/rapi/src/link/` |
| A controller can speak without a usable answer: a damaged command gets a bare `$NK`, then silence; three in a row give `Down` | `open_evse` `rapi_proc.cpp:133-140`, safety review 2027-01-02 |
| The link receives whole lines only, from `$` to CR; its snapshot is made once, at start. The RX pin has a pull-up, so a board alone receives none (to confirm, task 2.1) | `crates/rapi/src/reader.rs`, `link/mod.rs` |
| The HTTP reset already takes a link that is down for a pause: nothing can be sent, and Nova restarts with a closed gate | `crates/api/src/reset.rs`, `stopped` |
| The controller keeps its own safety and its own settings: the erase sends it nothing | `m4-physical-recovery` design |

## Decisions

**D1. No controller = the link is `Down` and nothing was heard since Nova started** (`Snapshot::heard`: set by
any whole line, whatever it says; an error there only refuses). `Syncing` is not enough, so the first seconds refuse. Whoever unplugs the controller from a board that stays
powered restarts the board first: Nova cannot tell this from a broken wire during a charge.

**D2. The same sequence.** The gesture, the latch, Off and the erase order do not change. Before Off and at each turn after
it, "no controller" replaces "unplugged and at rest"; `stopped()` still wants Off applied, in a fresh snapshot. A
controller that starts to answer in between is judged like any other: without its proof nothing is erased, Off stays.

**Residual.** With a wire broken, or a controller that hangs, since before the start of Nova, a car may be charging while the board is erased. The controller
goes on by itself, as it already did without Nova, and the erased unit starts with its gate closed. Accepted: the
gesture needs the enclosure open.

| Step | Failure | Result |
|---|---|---|
| Gesture | Nothing heard yet, link still `Syncing` | Refused, nothing changed |
| Gesture | Controller heard, now silent | Refused, nothing changed |
| After Off | A controller answers | Erases only with its proof that nothing is plugged in; else ends, Off stays |
| Before the first reading is published | Not known whether a controller answered | Refused |
| Gesture | The controller only sends errors or damaged lines | Refused, nothing changed |

Power cut, restart request, concurrent request and a stalled control core: as in the table of `m4-physical-recovery`.
