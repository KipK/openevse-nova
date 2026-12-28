# Design

## Context

Facts read in the code on 2026-12-28; nothing was measured.

| Fact | Where |
|---|---|
| Core 0's `Meter` opens a session at plug-in and closes it at unplug or at the next plug-in. It keeps one session. | `crates/evse-core/src/energy.rs`, `observe` |
| The meter is saved every 300 s while it changes, and at a close, at least 60 s after the last save. | `crates/config/src/manager.rs`, `EnergyWriter` |
| A session left open by a power cut is restored, then closed at the first readings without a vehicle. | spec `energy-meter` |
| A record holds 560 B at most, and the largest records of all kinds must fit in one page of 4,088 B. | `crates/nvs-map/src/map.rs`, `largest_items` |
| Both partition tables have a data partition `spiffs` of at least 128 KiB that Nova does not use. The flash-churn hook of the test images erases its last sector. | `partitions/*.csv`, `crates/nvs-map/src/partition.rs` |
| Flash calls run one at a time with a control turn between two. An erase every 2 s during a charge is a tested scenario. | spec `config-storage`, "Flash operations stall control for one operation at a time" |
| Storage is read at boot before core 1 runs control. | `firmware/esp32/src/storage.rs` |
| An ordinary answer is rendered in a buffer of 3,344 B. | `crates/api/src/render.rs`, `STATE_BUF` |

## Goals / Non-Goals

A list that is right in ordinary use and loses little in a power cut, with as little code as possible. Not an accounting log.

## Decisions

### D1. A row comes from the meter

`Meter::observe` returns the session that it closes: start, charging seconds, energy. If one snapshot closes a session and opens the next, it returns the old one. The list in `config` takes it when it holds at least 100 Wh, rounded down to 1 Wh.

A row is `{started_at_s, charge_time_s, energy_wh}`, three `u32`, 0 for an unknown date. The list is 50 rows in RAM (600 B), newest first in the order of the closes, whatever the clock did.

- A reset of the energy counter during a session: the row holds what was counted after the reset, like the Charge screen.
- A session that ends while such a reset is being saved is listed with what it held when it ended.

*Rejected*: the time between plug-in and unplug as the duration. It would count the hours that a schedule waits, and the Charge screen shows the charging time.

### D2. The date

The meter notes the moment a session opens, on the clock of this boot. The date is that moment in UTC, computed at once when the wall clock is set, else when it becomes set during the same boot: after a power cut, Nova is often ready before the router. It never changes afterwards.

It is saved with the meter, as optional entry 1 of the energy record: `session_started_at_s: u32 = 0`. So a session that goes on after a restart keeps its date. It stays unknown when the clock was never set between the plug-in and the next restart, and for the session that is open during the update that brings this change.

A vehicle already plugged in when Nova starts with no open session gets the moment Nova first saw it.

### D3. Two sectors of the data partition

The first two sectors of 4,096 B of the partition `spiffs`, found through the partition table at boot with the checks that `find_scratch_sector` already does (aligned, inside the flash, no overlap). No partition: the list lives in RAM only, and the log says so. 120 KiB stay free for the language packs and the certificates.

A row on flash is 32 B, 128 per sector:

| Bytes | Content |
|---|---|
| 0–3 | format 1, then three bytes 0xFF |
| 4–7 | number of the row, one more than the newest |
| 8–19 | start, charging seconds, Wh |
| 20–27 | 0xFF, room for a badge later |
| 28–31 | CRC-32 of the bytes before |

- **Boot**: read both sectors before control starts, keep the rows with a good format and CRC, sort by number, keep the newest 50. The sector of the newest row is the current one.
- **Append**: one write of 32 B in the first slot after the last used one of the current sector. Sector full: erase the other one unless blank, and go on there. The full sector still holds 128 rows, so the newest 50 are never at risk.
- **First use**: with no good row anywhere, the first append erases the first sector unless it is blank. This is what clears a file system left by the upstream firmware. Nothing is erased at boot.
- **Torn or damaged row**: the CRC refuses it and its slot counts as used. The others stay.

*Rejected*:
- A record in `nvs`: 50 rows do not fit in 560 B, would take a large part of the page that all records share, and would be rewritten and moved at each session.
- A file system: more code and memory for one short list.

### D4. After the meter, never before

A closed session is in the list at once. It is written to flash once a meter save that started after the close has succeeded. The order makes a double row impossible: before that save, a power cut restores the open session and it closes again; after it, the meter knows that the session is closed.

| Power cut | Result |
|---|---|
| During the charge | The session goes on, at most 300 s of counting behind |
| Between the unplug and the meter save | The session closes again at the next start, same row, same delay |
| Between the meter save and the write of the row, normally the next turn | The row is lost |
| During the write of a row | The row is lost, the others stay |
| During the erase of the old sector | The 50 newest rows are in the other one |
| Two sessions ended before one meter save (less than 60 s apart) | The first one is lost |

No write is added to the meter, and its save times do not change: a date that becomes known goes with the next save, and never causes one.

A write is one step of the `config` task, after every other step due: an Off, a setting and the meter go first, and one row is written per step. A restart that Nova makes waits for the rows that are due, within its existing 2,000 ms limit. A write that fails is tried again after the next meter save that succeeds; charging, settings and warnings do not change.

**Wear**: 4 sessions a day fill a sector in 32 days, so each sector is erased about 6 times a year. A faulty plug adds nothing, because each row needs 100 Wh.

### D5. Factory reset

After mode Off is stored and before the first record is erased, both sectors are erased unless blank, and the list in RAM is emptied. One attempt each: a history that cannot be erased is logged and never blocks the reset.

*Rejected*: a mark that hides the old rows. It would leave the habits of the former owner readable on the flash.

### D6. API

`GET /api/v1/history`, open like `GET /api/v1/state`, with the same Host and Origin checks:

`{"started_at_s":[1798459608,null],"charge_time_s":[7510,2400],"energy_wh":[12400,3100]}`

Three lists of the same length, newest first. In columns, 50 rows at their widest take about 1.7 KB, so one answer in the ordinary buffer is enough: no pages and no revision. A graph can use the columns as they are, and a later column is additive. 50 objects with named members could pass 3,344 B.

Nothing is added to the state. A page knows that the list may have changed when `energy.session_open` becomes false.

### D7. The History tab

Read when the tab opens, after a reconnection and when a session ends while it is shown. One line per session: date and short time in the zone of the phone or computer, energy in kWh, charging time as on the Charge screen. The page scrolls; no buttons.

| Key | EN | FR |
|---|---|---|
| empty | No charge yet | Aucune charge pour l’instant |
| no date | Unknown date | Date inconnue |
| note | Charges under 0.1 kWh are left out. Time without the pauses. | Les charges de moins de 0,1 kWh ne sont pas gardées. Durée sans les pauses. |

A failed read uses the existing message, never the empty text. Target: 900 B of gzip at most, 2,935 B are left.

## Risks / Trade-offs

- **An erase holds control for about 50 ms** once a month, as a settings change can today. Accepted under the existing rule.
- **Older image after a failed update**: it ignores the two sectors and drops the date of the open session. The list is still there after the next update.
- **Another firmware installed by hand** may write over the partition: Nova then starts an empty list.
- **Privacy**: anyone on the local network can see when the vehicle charges, as they can already see that it charges now.

## Migration

The list starts empty. Sessions before the update are not known.
