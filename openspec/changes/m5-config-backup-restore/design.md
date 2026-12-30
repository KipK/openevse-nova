# Design

## Context

| Fact | Evidence |
|---|---|
| Each settings resource checks its whole document, then stores it in one atomic record write, and applies it without a restart. A refusal or a failed write changes nothing. | `api/openapi.yaml` (`put` of `installer/{measurements,vehicle,shedding,solar,led,display-text,wake}`, `schedule`), `crates/config/src/manager.rs` (`stage_*`, `done`) |
| `installer/limits` and `installer/voltage` always need a session, and so does Access. The others need one unless their page is open. | `crates/api/src/route.rs` (`ENDPOINTS`) |
| No GET of these resources gives a password, a token, a badge or an access rule. The page already strips live values from the documents that carry some. | `web-ui/src/lib/mqtt.ts` (`toTopics`), `web-ui/src/lib/vehicle.ts` (`toVehicleSettings`) |
| A needed input without a source, or without a live reading, applies the shedding fallback. Changed topics clear the old readings. | `openspec/specs/load-shedding/spec.md` ("A limit that is set needs its topics", "Missing data applies the installer's fallback") |
| Turning solar off in mode Solar, or the schedule off in mode Scheduled, is refused. | `solar_mode_active`, `schedule_mode_active` |
| The schedule and the permanent limit are applied at once and stored within 30 s. | `LIMIT_WRITE_DELAY_MS` |
| The UI holds about 129,500 B of 131,072 B. | `m3-http-inputs/design.md` D5; measured again in task 0.1 |

## Decisions

### D1. In the page, not on the unit

The first draft added `GET` and `PUT /api/v1/installer/backup`. To make several records change as one, it needed a second version of the installer record as a "restore pending" mark, a boot state that refuses commissioning, settings and updates until the file is given again, a hold on the control core and an 8 KB request buffer. That is the riskiest record of the unit (circuit, phases, shedding), changed for a rare operation, and an older firmware installed by USB would read the mark as damage.

What it protected against is a charge on a mix of old and new settings. An installer who edits the pages one by one makes the same mixes today, and each is safe by the rules of its own resource. With Off required and the order of D4, an interrupted restore is an unfinished edit, visible and repeatable, not a new state.

The price: a restore is not atomic, and it needs the page to stay open. A script can use the same resources.

### D2. The file

```
{ "nova_settings": 1,
  "circuit": { "max_current_ma", "phases", "nominal_voltage_mv" },
  "shedding", "measurements", "vehicle", "solar", "schedule", "wake", "led", "display-text": the PUT document of each,
  "permanent-limit": { "limit_ma" } }
```

The keys are the names of the resources, so one table (key, path, page, document to PUT shape) drives the download, the comparison and the restore. The file is named `nova-<host name>-<date>.json`. No file is offered while one of the reads failed, while the unit has no circuit, or while it reports a record that it could not read, because the values shown are then defaults.

The settings of the file go through the same functions as the forms. Live values (`readings`, `mqtt_state`, `refused`) never enter it.

### D3. Reading a file

Refused before any write, with one sentence: not JSON, not an object, `nova_settings` other than 1, a circuit that differs from the charger's, or a section or field that the charger does not know (a file of a later Nova, or a wrong file). A field that is missing keeps the value of the charger, so a file made before an update can be restored after it. Values are not checked in the page: the unit checks them, and a refusal ends the restore at that page (D4).

Everything is shown as text, from the parsed object that will be sent. Nothing of the file is stored in the browser.

### D4. Comparing, then writing

1. Read every resource again. List each page that changes, with its fields: old value, new value. If nothing differs, say so.
2. Warn when the file turns load shedding off, and when it changes measurements: the new sources must be checked before leaving Off.
3. On confirmation, read again. If the charger changed since the list was made, show the new list and wait for a new confirmation.
4. Send the sections that differ, one at a time, through the usual queue. Load shedding goes first if the file enables it, else last: a restore that stops then leaves either the fallback or the old protection. The refresh delay that solar shares with load shedding is the one of load shedding.
5. Stop at the first refusal, lost answer, lock, mode other than Off, or when the page is left. Never repeat a request by itself.
6. After a stop, name the page where it happened, and compare again only on the installer's request. The list then shows what is left.

The page never changes the mode. It ends with: check the measurements, then choose the mode.

### D5. Size

Existing labels are used (names of the pages, refusals). Fields are shown under their name in the file (`power_limit_w: 9000 → 6000`): a table of translated names would cost about as much as the rest, for a list that the installer reads once. If the total passes the budget, cut texts, never raise the limit without the owner.

## Risks / Trade-offs

| Event | Result |
|---|---|
| Power cut, page closed, lock or lost link between two sections | The sections sent are in force, the others are as before, Off stays. Choose the file again |
| Cut within 30 s after the end | The schedule and the permanent limit may be the old ones. The comparison shows it |
| Answer lost | Said as unknown, nothing sent again |
| Someone leaves Off on another device during the restore | The page stops at the next state. Each section in force passed its own checks |
| Another installer edits meanwhile | Seen at step 3. In the second that follows, the last write wins, as between two open pages today |
| A topic moves from the vehicle to the measurements, or a topic is under the base topic of this charger | 422 that names the field. Clear it on its page, then restore again |
| Firmware just updated | 409 `image_not_confirmed` with its usual sentence. Nothing written for that section |
| A valid file with the wrong meter | The list and the warning show it. No software can tell |

**Invariants.** I1. No request is sent to write before the confirmation of the list shown. I2. The file and the restore never carry a password, a token, a badge, an access rule, the network, the broker or the circuit limits. I3. The restore never changes the mode, and writes nothing while the mode is not Off. I4. No write is sent twice for one confirmation.
