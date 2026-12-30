# Design

## Context

| Fact | Evidence |
|---|---|
| Each settings resource checks its whole document, then stores it in one atomic record write, and applies it without a restart. A refusal or a failed write changes nothing. | `api/openapi.yaml` (`put` of `installer/{measurements,vehicle,shedding,solar,led,display-text,wake}`), `crates/config/src/manager.rs` (`stage_*`, `done`) |
| `installer/limits` and `installer/voltage` always need a session, and so does Access. The others need one unless their page is open. | `crates/api/src/route.rs` (`ENDPOINTS`) |
| No GET of these resources gives a password, a token, a badge or an access rule. The page already strips live values from the documents that carry some. | `web-ui/src/lib/mqtt.ts` (`toTopics`), `web-ui/src/lib/vehicle.ts` (`toVehicleSettings`) |
| A needed input without a source, or without a live reading, applies the shedding fallback. Changed topics clear the old readings. | `openspec/specs/load-shedding/spec.md` ("A limit that is set needs its topics", "Missing data applies the installer's fallback") |
| Turning solar off in mode Solar, or the schedule off in mode Scheduled, is refused. | `solar_mode_active`, `schedule_mode_active` |
| The schedule and the permanent limit are applied at once and stored within 30 s. With read-only storage they are accepted and never stored: the charger then reports `storage_read_only`. | `manager.rs` (`set_schedule`, `LIMIT_WRITE_DELAY_MS`), `StateWarning` |
| The permanent limit is a command: the page does not send it while the controller link is down, syncing or stalled. The other sections do not need the controller. | `web-ui/src/lib/health.ts` (`chargeCommands`) |
| Just after an update, shedding, solar, measurements and vehicle are refused until the image is confirmed. The other sections are accepted. | `manager.rs` (`stage_system`, `set_schedule` have no such check) |
| The UI held 129,784 B of 131,072 B: 1,288 B are left. | `m3-http-inputs/tasks.md` 5.4; measured again in task 0.1 |

## Decisions

### D1. In the page, not on the unit

The first draft added `GET` and `PUT /api/v1/installer/backup`. To make several records change as one, it needed a second version of the installer record as a "restore pending" mark, a boot state that refuses commissioning, settings and updates until the file is given again, a hold on the control core and an 8 KB request buffer. That is the riskiest record of the unit (circuit, phases, shedding), changed for a rare operation, and an older firmware installed by USB would read the mark as damage.

What it protected against is a charge on a mix of old and new settings. An installer who edits the pages one by one makes the same mixes today, and each is safe by the rules of its own resource. With Off required and the order of D4, an interrupted restore is an unfinished edit, visible and repeatable, not a new state.

It is on the Firmware page (owner, 2026-12-27 and 2026-12-30: not a subject of Access), with the update, the restarts and the factory reset. That page can be opened without a password, but the section reads the circuit, which always needs a session: without one, the page shows a button that asks for the login, and nothing else.

The pages opened without a password are not in the file. Nova asks for the installer password again to change them, also with a session, so the restore would need a password field. It was tried: 119 B, over the budget. The owner chose to leave them out (2026-12-30). A new board protects every page but the schedule, so forgetting them leaves the charger more closed, never more open. The section says what the file does not hold.

The price: a restore is not atomic, and it needs the page to stay open. A script can use the same resources.

### D2. The file

```
{ "nova_settings": 1,
  "circuit": { "max_current_ma", "phases", "nominal_voltage_mv" },
  "shedding", "measurements", "vehicle", "solar", "schedule", "wake", "led", "display-text": the PUT document of each,
  "permanent-limit": { "limit_ma" } }
```

The keys are the names of the resources, so one table (key, path, page, document to PUT shape) drives the download, the comparison and the restore. The file is named `<host name>-<date>.json`. No file is offered while one of the reads failed, while the unit has no circuit, or while it reports a record that it could not read, because the values shown are then defaults.

The settings of the file go through the same functions as the forms. Live values (`readings`, `mqtt_state`, `refused`) never enter it.

### D3. Reading a file

Refused before any write, with one sentence for another circuit and one for all the other cases: not JSON, not an object, `nova_settings` other than 1, a circuit that is missing, incomplete or different from the charger's, or a section or top-level field that the charger does not know (a file of a later Nova, or a wrong file). A missing section, or a missing field of a section, keeps the value of the charger, so a file made before an update can be restored after it. Values are not checked in the page: the unit checks them, and a refusal ends the restore at that page (D4).

Everything is shown as text, from the parsed object that will be sent. Nothing of the file is stored in the browser.

### D4. Comparing, then writing

1. Read every resource again. List each page that changes, with its fields: old value, new value. If nothing differs, say so.
2. Warn when the file turns load shedding off. The new measurement sources are in the list, and the last message asks to check them before choosing a mode.
3. On confirmation, read again. If the charger changed since the list was made, show the new list and wait for a new confirmation.
4. Send the sections that differ, one at a time, through the usual queue, in this order: load shedding, measurements, vehicle, solar, schedule, wake, light, screen text, permanent limit. Load shedding moves to the end when the file has it off. So a restore that stops while it turns load shedding on leaves it on, and one that stops while it turns it off leaves it on too. When it is on before and after, a stop can leave the new limits on the old sources: the mode Off makes this acceptable, not the order. The refresh delay that solar shares with load shedding is the one of load shedding. When the file has load shedding off, solar is sent with the delay in use, and the new one goes with load shedding, last: a stop never leaves load shedding on with a longer delay.
5. Stop at the first refusal or lost answer, when the last state received is not Off, and when the page is locked or left. Never repeat a request by itself. The restore lives in the component: once it is gone it is over, also after a new login. The charger would not stop it, since the resources of an open page need no session.
6. After a stop, name the page where it happened (a lock or leaving the page removes the section and its message; choosing the file again shows what is left), and compare again only when the installer chooses the file again. The list then shows what is left.

The page never changes the mode. It ends with: check the measurements, then choose the mode. It does not say that the charger is in Off, since another device can change that at any time.

### D5. Size

Existing labels are used (names of the pages, refusals). Fields are shown under their name in the file (`power_limit_w: 9000 → 6000`): a table of translated names would cost about as much as the rest, for a list that the installer reads once. The limit is not raised without the owner.

Measured: the first page cost 2,341 B where 1,244 B were left. Without its introduction, Cancel, Try again and second warning it costs 1,907 B. The rest comes from the build, which shortens the message keys (`web-ui/scripts/message-keys.mjs`): a key was shipped in full in the table and at each use. A key that the code may build with `+` or a template keeps its name; the browser tests run on the result. Gain: about 950 B. On Firmware, with the button that asks for the login and the line that says what is left out, the change ends at +1,178 B, with 66 B left.

## Risks / Trade-offs

| Event | Result |
|---|---|
| Power cut, restart asked from another device, page closed, lock or lost link between two sections | The sections sent are in force, the others are as before, Off stays. Choose the file again |
| Cut within 30 s after the end | The schedule and the permanent limit may be the old ones. The comparison shows it |
| Answer lost | Said as unknown, nothing sent again |
| Someone leaves Off on another device during the restore | The page stops at the next state. Each section in force passed its own checks |
| Off ends, or the page is left, while a write waits behind another request of the page | That one write may still go. It passes the checks of its own resource; no other follows |
| Another installer edits meanwhile | Seen at step 3. In the second that follows, the last write wins, as between two open pages today |
| A topic moves from the vehicle to the measurements, or a topic is under the base topic of this charger | 422 that names the field. Clear it on its page, then restore again |
| Firmware just updated | 409 `image_not_confirmed` with its usual sentence for shedding, solar, measurements and vehicle. The restore stops there; a section sent before is stored |
| No controller link | Everything else is restored, and the restore stops at the permanent limit. Load shedding, if the file turns it off, stays on |
| Storage read-only | The first section that needs a write is refused. A schedule alone is accepted, and the charger's own warning says that it will be lost on restart |
| Vehicle record unreadable | The charger has no warning for it: the file holds empty vehicle sources, as the page shows them |
| Phone: connection suspended while the file is chosen | The comparison fails and says so. Choose the file again |
| The measurements change while a power limit is received | Saving the measurements forgets the received limit, as on their page. Only the configured limit applies until it is sent again (MQTT gives a retained one back at once). The guide says so |
| New voltage saved but Nova not restarted | The circuit check compares the stored voltage; the old one is in use until the restart. The guide says to restart |
| A valid file with the wrong meter | The list shows it, and the last message asks to check the measurements. No software can tell |

**Invariants.** I1. No request is sent to write before the confirmation of the list shown. I2. The file and the restore never carry a password, a token, a badge, an access rule, the network, the broker or the circuit limits. I3. The restore never changes the mode, and starts no write while the last state received is not Off. I4. No write is sent twice for one confirmation.
