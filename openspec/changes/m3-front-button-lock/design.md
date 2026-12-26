## Context

Once synced, Nova sends `$FF B 0`: the controller stops acting on its button and reports each press as `$AN`. Nova then decides. The lock is one more condition at that point.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | With `$FF B 0`, a press only sends `$AN` | `main.cpp`, `ChkBtn` |
| F2 | This code is compiled only with `BTN_MENU`, which the Wi-Fi builds of 9.0 leave out: no action and no `$AN` | `open_evse.h` |
| F3 | The test charger, on 9.0 since 2026-12-26, reports `button_owned` false | `GET /state` |

## Decisions

### D1 The lock is in the press handler, not in the controller
`$FF B` is already 0 when Nova owns the button. Nothing to write to the EEPROM, and nothing to undo.

### D2 A user setting
Whoever can open Nova's page can already pause or resume. A PIN on the lock alone would protect nothing. It is a comfort setting, not an access right, so it may be an optional entry of the user record: an older image drops it and the button works again.

### D3 Refused when it would have no effect
A switch that shows "locked" while the controller obeys its button would be a lie. A stored lock stays when the controller changes, and is shown with `button_owned`.

## Failure modes

| Failure | Result |
|---|---|
| Nova stopped or link down | the controller still has `$FF B 0`: a press does nothing, as today |
| Controller replaced by one that keeps its button | the press acts; seen as an external stop, as today |
| Press during a restart of Nova | lost, as today |

## Risks / Trade-offs

- [Someone expects an emergency stop] → text of the page and of the guide.
- [No hardware for the check: F3] → needs a controller with firmware 8.2, see task 3.1.
