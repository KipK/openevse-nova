## Context

| # | Fact | Source |
|---|---|---|
| A1 | A user pause yields to a wake read as a press: last read asleep, Nova's `$FS` accepted, no cut since, and a press can act on the controller | `run_state.rs` `on_state` [code] |
| A2 | A reading during a resync comes from an unsolicited `$AT`; the `$GS` that ends it is judged with the link already up | `m2-stop-while-resyncing` A2, A3 [code] |
| A3 | A reboot whose bytes are all lost is recognised by the boot lock shown again, a lower charging time or a changed `$GG` voltage. Without the lock and with a controller already charging again, the `$GS` that ends the resync may show none of them. The Wi-Fi builds of the controller compile the lock; the installer can turn it off | `rapi` `link/replies.rs` `status_shows_reboot`, `link/voltage.rs`; audit M0; `installer.rs` [code] |
| A4 | An awake report by the controller itself, without a press or a reboot, comes from its delay timer | `open_evse` `main.cpp` l.2344 [code] |
| A5 | `NotFollowed` (an `$OK`, the flag unchanged) is remembered with the firmware string until Nova restarts, over cuts and reboots; a refusal only for its sync generation | `charger/mod.rs` `button_failed_on`, `button_refused_gen` [code] |

## Decisions

### D1. Only a reading with the link synced ends the distrust

`after_cut` is set by a link cut, an installer command and, new, a handled controller reboot. A reading clears it only with the link synced (`link_up`). `in_cut` keeps its own meaning (a sleep reported in a cut is a user's stop), which a handled reboot does end.

*Not chosen:* only delaying the clearing. With no cut before it, a handled reboot never set the flag, so that case stayed (test with `cut = false`).

### D2. A wake is a press only on a controller known to keep its button

`on_state` gets "no press" unless `NotFollowed` was seen on this firmware (A5) and the button is neither owned nor absent now. The other uses of "no press can act" (hand-over, a vehicle's report in a cut, unlock) keep the strict rule, owned or absent: there, not knowing must count as a possible press.

*Not chosen:* remember the absence across syncs: a replaced controller could have a button, and the first sync would stay open. Ask again after a `Failed` request: more `$FF` traffic, and the window stays.

## Failure modes

| Situation | Result |
|---|---|
| Press during a resync, on a controller that keeps its button | Undone: the pause stays, a second press after the sync ends it. As after a cut today |
| Press before Nova knows that the button is kept (first sync after its start), or all three answers lost there | Undone; until the next sync in the second case. Resume from the page, MQTT or a badge works |
| Controller before generation 8, or of unknown version, with a button | A press no longer ends a user pause. Such versions are below the supported 8.2.3 |
| Controller replaced by one with another firmware string | Not known again until `NotFollowed`: the pause stays |
| Controller replaced by one with the same string, its button already disabled | Owned: the pause stays |
| Controller replaced by one without a button and the same string as a kept one | A wake ends the pause, as today, until Nova restarts |
| Button kept, no boot lock, link synced: a reboot whose `$AT 00` and `$AB` are lost, then `$AT 03` | The pause ends, as today: nothing tells it from a press. Accepted |
| Button kept: the controller's delay timer wakes it, link synced | The pause ends, as today: the same `$AT 03` as a press. Accepted |
| Repeated wakes of the controller | `$FS` each time, as for an owned button. The minimum off time is untouched |
| Nova's own pause (gate, dwell) | Not concerned: only a user pause is judged here |

## Risks / Trade-offs

- [The pause can outlast a real press] -> safe side: the charge does not start, and the user can ask again.
