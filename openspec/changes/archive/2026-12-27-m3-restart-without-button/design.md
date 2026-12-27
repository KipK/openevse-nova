## Context

`button_owned()` guards four places in `evse-core`: the hand-over offer (`own_pause_to_hand_over`), the release of the boot lock during a wait (`pause_unlocks`), the end of a user pause by a local wake (`on_state`), and the state shown. It reads one flag of `$GE`, so "refused" and "no button" look the same.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$FF B` and the code that reads the button and acts on it (`BtnHandler`, `ChkBtn`) are under the same `#ifdef BTN_MENU` | `rapi_proc.cpp`, `main.cpp`, 8.2.x, 9.0.0 and the 9.4.3 development branch |
| F2 | This has been so since `$FF B` was added, on 2020-03-27 (6.1.x). An older controller refuses `$FF B` and has a working button | commit `c226ad8` |
| F3 | Without the letter, the controller answers `$NK` with the sequence id and writes nothing | `rapi_proc.cpp`, `default: rc = -1` |
| F4 | `BTN_MENU` is off by default since 2026-02-18; only the build without Wi-Fi turned it on | commit `66f05e7`, `targets/m328p/platformio.ini` |
| F5 | Without the button, the controller sleeps by itself only through its delay timer (compiled with a clock, `HAVE_RTC`) or its own time and energy limits, which Nova never sets | uses of `Sleep()` |
| F6 | The link gives the same outcome, `RejectedByController`, for a refused `$FF` and a refused `$GE` | `replies.rs` |
| F7 | The controller model of the tests refuses `$FF B` and still acts on presses (`btn_menu = false`). By F1 and F2, no controller of generation 8 or later does both; an older one does | `charger_run_state.rs` |
| F8 | The test charger (`D9.0.0.legacy`) has no front button (owner, 2026-12-27) and reports `button_owned` false | `GET /state`, 2026-12-26 |
| F9 | It answers `$FF B 0 :0B` with `$NK :0B`: the refusal carries the sequence id | its log after a restart, 2026-12-27 [L3] |
| F10 | `Variant::parse` expects a number first, so `D9.0.0.legacy` is unknown: its flags are read with the v9 table, but the cable detection always counts as inactive and an "untested controller" event is emitted | `typed.rs`, `variant.rs` |

F1 to F5 come from reading the source; F9 confirms F3 on the test charger.

## Goals / Non-Goals

**Goals:** the same behaviour on 9.x Wi-Fi builds as on 8.2 with an owned button. **Non-Goals:** guessing from the version alone; any change for a button that exists.

## Decisions

### D1 The refusal of the write is the proof
Three states instead of two: owned, absent, not owned. Absent needs the `$NK` to `$FF B 0` itself (F1, F3), twice and with no `$OK` (D9). The version alone would be wrong for someone who builds 9.x with `BTN_MENU`: that controller accepts the command and the button becomes Nova's, as on 8.2.

### D2 Generation 8 at least
F2 excludes the oldest controllers. 7.x would qualify, but Nova does not test it. A version that Nova cannot read is not absent either. This is why `D9.0.0.legacy` must be read as 9 first (D7).

### D3 Valid for one sync generation
Nova asks once per sync, as today. The refusal writes no EEPROM, so asking again costs two frames. The refusal is stored as the sync generation in which it came, and compared; no event has to clear it. Between a sync and the answer, the button is "not owned": no offer. A note set before a link cut follows the existing rule: link down ends the offer.

### D4 One predicate for the three rules
`no_local_press()`: owned or absent. The state keeps `button_owned`, whose meaning does not change. For the user pause, absent goes to the safer side: the pause holds.

### D5 The hand-over itself does not change
Only the condition of the offer does. The note, its number, the reset cause, the boot lock check, the 15 s limit and the 30 s before a `$FE` stay.

### D6 The controller model follows F1 and F2
`btn_menu = false` now means that presses do nothing. A third model, an old version, refuses the command and has a live button: it holds the generation check of D2. The tests that need a live button that Nova does not own use a controller that accepts the command and keeps its flag, which is what "not followed" is for.

### D7 One version prefix accepted, not any
Only `D` is known, from the build files of the controller. The text shown stays as received. From generation 9 on only: development builds of 8.x already have the boot lock flag 0x2000, which only the v9 table reads, so they stay unknown. Taken over from `m3-controller-health`, because this change decides by the generation.

### D8 Silence is not "not followed"
Three lost answers used to end as "not followed", after which Nova does not ask again until it restarts. A request without any `$OK` now ends as failed, and the next sync asks again.

### D9 Two refusals, not one
The checksum is a plain XOR: a `$FF B 0` that loses two equal bytes (both `F`, or two spaces) still passes it, and a controller that has a button refuses it as an unknown command, with the right sequence id. Believed at once, that refusal would let Nova undo a stop: a gate pause is offered, and two presses while Nova is down (wake, stop) look like that pause. So the first refusal is a failed attempt like any other: `$GE`, then `$FF` again, within the 3 attempts. An `$OK` in the same request proves that the letter exists, and then no refusal counts. The link already asks twice before it believes a refusal during a resync.

## Failure modes

| Failure | Result |
|---|---|
| `$NK` damaged or without sequence id | not the proof: read `$GE` again, as today |
| A good controller refuses once by mistake (damaged frame that passes the XOR) | not the proof (D9): asked again after a `$GE`. Residual: the same damage on two frames in a row, then a restart during a gate pause and two presses while Nova is down |
| Power cut during a wait, no button | new: Nova pauses, then releases the boot lock with `$SB` after the minimum off time, as with an owned button. `$SB` only clears the lock; the controller stays asleep |
| Delay timer puts the controller to sleep | unchanged: with a button owned the same case exists (residual R7 of `m2-pause-across-restart`) |
| Nova crashes before the button is known | external stop, as today |
| Controller restarts while Nova is down | awake, or its boot lock shows: no takeover, as today |
| Controller flashed with a build that has a button, while Nova is down | it restarts, so the line above applies |
| `$NK` later than the 2 s timeout | a stale reply, ignored; `$FF` is sent again after a `$GE` |
| Another feature request in progress | not owned until the next sync. Nothing else asks today; `m3-cable-current-detection` must ask for the button first |
| Link cut after the refusal | no offer until the next sync has its own refusal and the pause is confirmed again |
| Restart at the end of an update | the update pause is Nova's own and is offered like any other |
| The update that installs this change | the running image offers nothing: a pause at that moment still needs one Resume |
| Several restarts of Nova in a row | each one needs a confirmed pause and a new refusal before it offers again, as today |

## Risks / Trade-offs

- [A future controller refuses `$FF B` and acts on its button] → F1 is to be checked again for each new controller generation; noted in the `rapi-protocol` skill.
- [Tests changed with the code] → D6 is a task of its own, done first, with the present code still passing.
