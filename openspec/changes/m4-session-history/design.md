# Design

## Context

Facts read in the code on 2026-12-28; nothing was measured.

| Fact | Where |
|---|---|
| Core 0's `Meter` opens a session at plug-in, or at boot for a vehicle seen with no open session. It closes it at unplug (two readings without a vehicle) or at the next plug-in. It keeps one session. | `crates/evse-core/src/energy.rs`, `observe` |
| The meter is saved every 300 s while it changes, and at a close, at least 60 s after the last save. A restart asks for one save at once, unless one of its gates refuses. No save before the image mark. | `crates/config/src/manager.rs`, `EnergyWriter`; `crates/api/src/reset.rs`, `EnergyFlush` |
| A reset or an import of the counter stores a record built when it was staged, not when its store starts. | `crates/evse-core/src/energy.rs`, `stage` |
| A session left open by a power cut is restored, then closed at the first readings without a vehicle. | spec `energy-meter` |
| A record holds 560 B at most, and the largest records of all kinds must fit in one page of 4,088 B. | `crates/nvs-map/src/map.rs`, `largest_items` |
| Both partition tables have a data partition `spiffs` of at least 128 KiB that Nova does not use. The flash-churn hook of the test images erases its last sector. | `partitions/*.csv`, `crates/nvs-map/src/partition.rs` |
| Flash calls run one at a time with a control turn between two. An erase every 2 s during a charge is a tested scenario. | spec `config-storage`, "Flash operations stall control for one operation at a time" |
| Storage is read at boot before core 1 runs control. The partition table is in the boot buffer only until `open` reuses it. | `firmware/esp32/src/storage.rs` |
| One flash operation takes 0.2 s at worst with its spacing and its control turn; a settings store up to 700 ms counts as normal. | `firmware/esp32/src/validity.rs`, the comment on the mark; `crates/api/src/reset.rs`, `ENERGY_FLUSH_SLOW_OP_MS` |
| An ordinary answer is rendered in a buffer of 3,344 B. | `crates/api/src/render.rs`, `STATE_BUF` |

## Goals / Non-Goals

A list that is right in ordinary use and loses little in a power cut, with as little code as possible. Not an accounting log.

## Decisions

### D1. A row comes from the meter

`Meter::observe` returns the session that it closes: start, charging seconds, energy. If one snapshot closes a session and opens the next, it returns the old one. If it closes both, it still returns the older one: the other lasted less than the gap between two snapshots. When a vehicle replaces another within one snapshot, the energy since the snapshot before (normally 0.5 s) goes to the total only. The list in `ConfigManager` takes it when it holds at least 100 Wh, rounded down to 1 Wh.

A row is `{started_at_s, charge_time_s, energy_wh}`, three `u32`, 0 for an unknown date. The list is 50 rows in RAM (600 B), newest first in the order of the closes, whatever the clock did.

- A reset of the energy counter during a session: the row holds what was counted after the reset, like the Charge screen.
- A session that ends while such a reset is being saved is listed with what it held when it ended.

*Rejected*: the time between plug-in and unplug as the duration. It would count the hours that a schedule waits, and the Charge screen shows the charging time.

### D2. The date

The meter notes the moment a session opens, on the clock of this boot. The date is that moment in UTC, computed at once when the wall clock is set, else when it becomes set during the same boot: after a power cut, Nova is often ready before the router. It never changes afterwards, and a reset or an import of the counter keeps it.

It is saved with the meter, as optional entry 1 of the energy record: `session_started_at_s: u32 = 0`. So a session that goes on after a restart keeps its date. The comparison that makes a save due ignores the date. The date stays unknown for a session that closes before the clock is set, when no meter save followed it before a restart (the clock was never set, or was set after the last change of the energy), and for the session that is open during the update that brings this change: a session restored without a date has no plug-in moment in this boot, so it never gets one.

A vehicle already plugged in when Nova starts with no open session gets the moment Nova first saw it.

### D3. Two sectors of the data partition

The first two sectors of 4,096 B of the partition `spiffs`, found through the partition table at boot with the checks that `find_scratch_sector` already does (aligned, inside the flash, no overlap), and at least three sectors long, so the last one is never one of ours. No such partition: the list lives in RAM only, and the log says so. 120 KiB stay free for the language packs and the certificates, which must leave sectors 0 and 1 alone.

A row on flash is 32 B, 128 per sector:

| Bytes | Content |
|---|---|
| 0–3 | format 1, then three bytes 0xFF |
| 4–7 | number of the row, one more than the newest |
| 8–19 | start, charging seconds, Wh |
| 20–27 | 0xFF, room for a badge later |
| 28–31 | CRC-32 of the bytes before |

- **Boot**: read both sectors before control starts, keep the rows with a good format and CRC, sort by number, count two rows of the same number once, keep the newest 50. The sector of the newest row is the current one.
- **Append**: one write of 32 B in the first slot after the last used one of the current sector. A row keeps its number until its write succeeds, so a write that landed but was reported failed cannot make two rows. Sector full: erase the other one, and go on there. The full sector still holds its rows, so the newest 50 are at risk only when more than 78 of its slots were spent on failed or torn writes.
- **First use**: with no good row anywhere, the first append erases the first sector. This is what clears a file system left by the upstream firmware. Nothing is erased at boot.
- **Read error at boot**: the list stays in RAM for this run and nothing is written. A factory reset still erases both sectors.
- **Own range check**: every write and erase is refused unless it lies whole inside the two sectors found at boot. The check of the record map protects `nvs` only.
- **Always erased before its first row**, even when it reads blank: an erase cut by a power loss can leave a sector that reads blank and does not hold.
- **Torn or damaged row**: the CRC refuses it and its slot counts as used. The others stay.

*Rejected*:
- A record in `nvs`: 50 rows do not fit in 560 B, would take a large part of the page that all records share, and would be rewritten and moved at each session.
- A file system: more code and memory for one short list.
- The queue of `sequential-storage`, already a dependency: its own page format and repair rules, and a format step before the first use over foreign data.

### D4. After the meter, never before

A closed session is in the list at once. It is written to flash once a meter record **built after the close** is stored. A periodic or close save builds its record when it starts; a reset or an import builds it when it is staged, so one staged before the close does not count, and one staged after it does. The order makes a double row impossible: before that store, a power cut restores the open session and it closes again; after it, the meter knows that the session is closed.

| Power cut | Result |
|---|---|
| During the charge | The session goes on, at most 300 s of counting behind |
| Between the unplug and the meter save | The session closes again at the next start with the values of its last save, at most 300 s behind. Under 100 Wh, it is not listed |
| The same, and a vehicle is connected at the next start | The session goes on |
| The same, after a reset of the counter during the session | Only what followed the reset, often nothing |
| Between the meter save and the write of the row, normally the next turn | The row is lost |
| During the write of a row | The row is lost, the others stay |
| During the erase of the old sector | The 50 newest rows are in the other one |
| Two sessions ended before one meter save (less than 60 s apart) | The first one closes again, the second one is lost. With a vehicle connected at the next start, the first one goes on |
| Before the image mark, about 30 s after the start of a new version | No meter save, so no row: as between the unplug and the meter save |

Two rarer cases, both without a double row. A counter reset stored while one session ends and the next begins can leave the meter with nothing to save: the row then waits for the first energy of the next session, and a restart before it loses the row. In the same way, a vehicle replaced at once by another that has not charged yet can keep the date of the first one after a restart, normally a few minutes early.

No write is added to the meter, and its save times do not change: a date that becomes known goes with the next save, and never causes one.

The list and the rows that wait live in `ConfigManager`, which gives the history step last, after the energy meter. **A history step is one flash call**: the erase of a sector, or the write of a row. After it, the `config` task goes back to its first step (the latest snapshot, then every operation due) before the next history step and before the next call of a firmware update. So an Off commanded during a step is stored before the next one.

- It sets `OP_IN_FLIGHT`, so a restart does not cut it, and counts in `OPS_RUN`, so the final vehicle check of an update starts again after it. It does not write `LAST_OP_MS`, which tells the meter flush how fast the settings storage is.
- A write that fails stops all rows until the next meter store that succeeds. Charging, settings and warnings do not change. If no charge follows before a restart, that row is lost.
- A row that may not start now gives no deadline, or the `config` task would never sleep.

**Restart.** Nova's restart waits for the rows that are due, within its existing limit of 2,000 ms. Once a restart is asked, a history step starts only when the restart allows it, under the manager lock, step by step: the meter flush is skipped or its attempt has ended, and at least 1,400 ms of the limit are left (`ENERGY_FLUSH_MIN_LEFT_MS`: the step, then an Off that arrives during it). Else the row is not waited for and is lost, as in a power cut. A failed row is not waited for. When the meter flush itself is skipped (a user write pending, slow or read-only storage, no image mark), the session closes again after the restart, with the values of its last save.

**Wear**: 4 sessions a day fill a sector in 32 days, so each sector is erased about 6 times a year. A faulty plug adds nothing, because each row needs 100 Wh.

### D5. Factory reset

After mode Off is stored and before the first record is erased, both sectors are erased. Each one is tried up to 3 times, 1,000 ms apart, by the existing retry of a reset step, then logged and skipped. The third failure moves to the next step and clears the count in the same call, so the warning `reset_stalled` never shows and a restart that waits does not cut the reset. Without a data partition these steps do not exist. A history that cannot be erased never blocks the reset, and one refused flash call does not leave it there. The list in RAM and the rows that wait are emptied when the reset begins, and nothing enters the list until the restart. A power cut during the reset leaves the unit commissioned, in mode Off, as today: the reset must be asked again.

*Rejected*: a mark that hides the old rows. It would leave the habits of the former owner readable on the flash.

### D6. API

`GET /api/v1/history`, open like `GET /api/v1/state`, with the same Host and Origin checks:

`{"started_at_s":[1798459608,null],"charge_time_s":[7510,2400],"energy_wh":[12400,3100]}`

Three lists of the same length, newest first. In columns, 50 rows at their widest take about 1.7 KB, so one answer in the ordinary buffer is enough: no pages and no revision. The rows are copied under the lock and rendered outside it. A graph can use the columns as they are, and a later column is additive. 50 objects with named members could pass 3,344 B.

Nothing is added to the state. A page knows that the list may have changed when `energy.session_open` becomes false, or when `energy.session_wh` goes down (a quick change of vehicle). The list and the meter are under one lock, so a state that shows the end is never ahead of the list.

### D7. The History tab

Read when the tab opens, after a reconnection and when a session ends while it is shown. One line per session: date and short time in the zone of the phone or computer, energy in kWh, charging time as on the Charge screen. The page scrolls; no buttons.

| Key | EN | FR |
|---|---|---|
| empty | No charge yet | Aucune charge pour l’instant |
| no date | Unknown date | Date inconnue |
| note | Charges under 0.1 kWh are left out. Time without the pauses. | Les charges de moins de 0,1 kWh ne sont pas gardées. Durée sans les pauses. |

A failed read uses the existing message, never the empty text. Target: 900 B of gzip at most, 2,935 B are left.

### Failure modes

| Step | Flash error | Power cut | Restart asked | Factory reset asked |
|---|---|---|---|---|
| Read at boot | RAM only for this run, nothing written | Read again | Not possible yet | Still erases |
| Erase of a sector | All rows wait for the next meter store, then erased again | Newest row is in the other sector: erased again before its first row | Waited for; next step only if allowed | Starts after it |
| Write of a row | Slot spent, same number again after the next meter store | Row lost, slot spent | Waited for; next step only if allowed | Starts after it |
| Erase in the reset | 3 tries, then logged and skipped | Unit commissioned, Off; reset asked again | Held until the reset ends, as today | Already running |

## Risks / Trade-offs

- **A history that a factory reset could not erase** after 3 tries is shown again after the restart, to the new owner too. The log says so. The other choice, a reset that never ends, is worse.
- **An erase holds control for about 50 ms** once a month, as a settings change can today. Accepted under the existing rule.
- **Older image after a failed update**: it ignores the two sectors and drops the date of the open session. The list is still there after the next update.
- **Another firmware installed by hand** may write over the partition: Nova then starts an empty list.
- **Privacy**: anyone on the local network can see when the vehicle charges, as they can already see that it charges now.

## Migration

The list starts empty. Sessions before the update are not known.
