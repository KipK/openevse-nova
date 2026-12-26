# Design

## Context

Starts from the merge of `m3-mqtt-discovery` into `main`; it does not wait for the hardware checks or the archive of that change. It is archived after it, because it modifies requirements that change adds.

`m3-vehicle-data` comes next and is the first user of this format.

## Facts

| # | Fact | Evidence |
|---|---|---|
| F1 | An image that reads a version above its own finds the record unreadable | `config/src/record.rs:728-732` |
| F2 | A read-only map gives the manager every record as unreadable: installer maximum 0 mA, mode Off, PIN recovery | `firmware/esp32/src/storage.rs:82-90` |
| F3 | A read-only map is never marked valid, and refuses every later store and erase | `firmware/esp32/src/validity.rs:205`; `nvs-map/src/map.rs`, `write_records` |
| F4 | Loading a map may finish a collection that a power cut interrupted. No record changes | `nvs-map/src/map.rs`, module doc "first recovery rule" |
| F5 | A trial image invalidates its own `otadata` entry early in boot; any reset before the mark boots the previous image. Without a previous image, nothing rolls back | `firmware/esp32/src/validity.rs:8-19`, L2 `test_image_validity.py` |
| F6 | Before the mark, MQTT, shedding and solar stores are refused. User, limits, system, credentials and provisioning are written | `config/src/manager.rs:1511-1526`, `1626`; `formats.rs:28` |
| F7 | The user record is never deferred: it carries the Off | `config/src/manager.rs:1080-1089` |
| F8 | Limits over an unreadable installer record are refused before the mark only because no older version can hold "shedding settings lost" | `config/src/manager.rs:1467`, `record.rs:354` |
| F9 | postcard writes a nested structure inline, so a flat one with the same field order gives the same bytes | `config/src/dto.rs:207`; proved by the golden files in task 2.1 |
| F10 | `postcard::take_from_bytes` returns the bytes that follow the value | used at `config/src/record.rs:935` |
| F11 | Largest records, envelope included: user 163 B, installer 30, system 467, credentials 60, provisioning 70, energy 33. MQTT 658, over the 560 allowed | calculated, except MQTT (L1); task 2.3 tests them |
| F12 | `Secret` has no serde implementation, on purpose | `config/src/secret.rs:3-5` |
| F13 | A panic and a requested restart end in the same reset, cause 3: the cause alone does not tell them apart | `firmware/esp32/src/main.rs:101`, `restart.rs:365`, `watchdog.rs:42-48` |
| F14 | Words in RTC memory are kept by a requested restart, a panic and a watchdog reset, and zeroed at power-on. `build.sh` accepts 12 B of them, the hand-over note | `firmware/esp32/src/handover_note.rs:12-18`, `build.sh:141`; seen on hardware, `m2-pause-across-restart` task 0.2 |
| F15 | An MQTT record of version 3 or 4 of 559 or 560 B has no room for the two flags of version 5 | `m3-mqtt-discovery`, design D7 |
| F16 | The record versions held by the two devices | **not known**: the transition image reads every one released before 0x80 |
| F17 | A PIN login needs a readable credentials record, an upload a writable storage | `manager.rs:915-919`; main spec `firmware-update`, "Updates start only from a confirmed image" |
| F18 | At start, before the tasks and core 1, the storage can be written. The watchdog leaves 60 s. Each write or erase waits up to 120 ms for a control loop that does not run yet | `firmware/esp32/src/main.rs:204-213`, `watchdog.rs`, `flash.rs` (`space`, `core1_turn`) |

## Decisions

### D1. One module for the stored format

`crates/config/src/schema.rs` declares each record once: the fixed fields in wire order with their units, then its optional entries. The nested version chain, `dto.rs` and the selection of a version by value go away.

These structures stay private to the crate (F12). Domain types stay apart, so a change in `evse-core` cannot change the flash format. A new option is therefore one line in the schema, plus its domain field, its conversion and its validation.

Validation stays in `validate.rs`, scheduling of writes in `manager.rs`.

### D2. Record format

`key u8 | version u8 | fixed part | entries | CRC-32 LE`

- **Version** is 0x80 for every kind. An older image reads it as newer, hence unreadable (F1).
- **Fixed part**: the postcard bytes of the newest layout today (user 3, installer 4, MQTT 5, the others 1), unchanged. Golden files freeze it.
- **Entry**: number `u8`, never 0; length `u16` LE; one postcard value of exactly that length. Numbers strictly ascend in a record. An entry at its default is not written.
- **Reading**: absent gives the default, unknown is skipped, known is validated. A number out of order, a wrong length, bytes left over or an invalid value make the whole record unreadable, with the existing rule of its kind.
- **Size**: 560 B in all. `over_bytes` of the MQTT record counts its entries. Every other kind fits with everything at its maximum, so an Off, a lower installer maximum or an energy save is never refused for its size.

A small local macro lists the entries of a record (number, type, default) and gives the read, the write and the size. A constant assertion checks that the numbers ascend.

Every version released from 0x80 on stays readable, without a change in the meaning of any value.

Rules for whoever adds an option. They are written in `schema.rs`, and each entry must give a text "if dropped", which the macro requires:
- A number is allocated above the last one used in that record, and is never reused or given another meaning, unit or type.
- An entry never carries, lowers, or changes the meaning of: Off, the installer maximum, the phase count, a load shedding limit, fallback or input (topic, unit, sign), a permission gate, or access. That needs a new version. A comfort limit on a session (time, energy, state of charge, range) may be an entry.
- In the fixed part and in an existing entry: no new variant, no new accepted value, no wider or narrower range, without a new version. An older image would find the whole record unreadable. The fixed part holds what an older image must apply (for example Off), an entry holds the rest.
- An entry stays valid whatever an older image changes in the rest of the record.
- An entry never blocks an Off. In a write of the user record, one that cannot be encoded is left out alone; if one is out of range, all are left out (`encode_despite_entries` in `codec.rs`). A session limit out of range is still removed before that, in `manager.rs` (`as_written`).

A test fails when the installer, credentials or access-point record gains an entry that is not in its list of allowed ones, empty today.

### D3. An older image drops the options it does not know

**Decision.** Unknown entries are skipped on read and are not written back. The first version of this proposal kept them through every edit.

**Why.** After the mark there is no automatic rollback of that image, and before it the MQTT, shedding and solar settings cannot be stored (F6). So an older image meets an unknown entry only if a new image stored it in the user, limits, system or access-point record before its mark, and then failed. That is at least 30 s, longer without a network, and the whole run if a record is unreadable. Keeping the bytes needs a store of up to about 3 KB of static memory (estimate), a size budget per record, and care in every write path.

**What is lost.** In that case, one comfort setting chosen in that time goes back to its default at the next change. Going back by hand to an earlier firmware loses more options, and is not supported before publication.

**Adding it later** needs no new format: an entry carries its number and length, so an image can copy it without understanding it. As numbers only grow, the unknown ones are the last of the record. An image from before that addition would still drop them.

### D4. Before the image mark

All images of this baseline write the same version, so the choice of a version by value goes away: a session limit, a schedule or a three-phase count is stored at once. What stays:
- `ROLLBACK_SAFE`, now with (kind, 0x80), and `ROLLBACK_KINDS`. A kind or version outside them waits for the mark. A constant assertion requires the current version of the user and installer records to be in `ROLLBACK_SAFE`: whoever introduces 0x81 for one of them cannot compile without deciding how an Off and a lower maximum are written before the mark;
- nothing of the MQTT kind before the mark; MQTT, shedding and solar changes refused, energy saves waiting;
- the Off never waiting.

One refusal becomes explicit (F8): before the mark, installer limits over a record found unreadable at start are refused with `ImageNotConfirmed`. Otherwise a new image with stricter rules would replace a record that the previous image still reads.

### D5. Storage from an earlier format

An earlier format is a version from 0x01 to 0x7F. After loading the map, `storage.rs` counts the intact records (valid CRC, own key):

| Intact records | Meaning | What the firmware does |
|---|---|---|
| at least one earlier, none of 0x80 or above | not converted | logs it and calls `map.set_read_only()`; F2 and F3 give the rest: nothing written, no charge, no login or claim, no mark |
| earlier and 0x80 or above | an older image wrote on a converted unit, or the conversion is not finished | each earlier record is unreadable, by the rule of its kind; the others apply |

The second line matters: an image from before this change, installed on a converted unit, finds nothing readable and writes mode Off in the old format before it goes back. Making the whole storage read-only would then lock the unit.

A unit that was not converted:

| Installed by | Result |
|---|---|
| OTA, any later version | The new image starts, writes no record, does not charge and is not marked. It has lost its Wi-Fi settings: it opens its own access point with the default password. It refuses a new upload, and a factory reset cannot finish. The next restart, a power cycle, brings back the previous image with all its settings. An Off chosen meanwhile is applied, reported as not saved, and lost at that return: the mode stored before applies again |
| USB | The same state, with nothing to go back to. It stays until the storage is replaced over USB |

**Rule: no unit receives a firmware built after this change is merged before the transition image has converted its storage (D6).**

### D6. Conversion of the two devices, by OTA

A **transition image**: the last revision that reads the old formats, plus a small patch. It lives on its own branch `nvs-transition`, is never merged into `main`, and is kept until both devices are done. It includes `m3-mqtt-discovery`.

**It converts at start, never while running.** Right after the map is loaded, nothing else exists yet: no Off, upload, factory reset or second writer to order against.

| Start | What it does with the records of an earlier format |
|---|---|
| Trial, its own `otadata` entry invalidated and read back (F5) | **Check**: converts each one in memory, decodes the result with the same functions as a start (0x80 translation, then the decoder of the kind) and compares the values. No write. A crash brings back the previous image and its untouched storage |
| Image already marked valid when it starts, after a requested restart | The same check of all of them first. Only if all pass, stores them one by one and stops at the first error. It restarts by itself only if it tried at least one store. If a check fails or nothing is left, the start goes on normally |
| Any other: power-on, panic, watchdog, `otadata` unreadable | Nothing |

Nothing rolls back after the mark, so a fault must not become a crash loop. The requested restart is known by a fourth word in RTC memory (F13, F14), cleared at start before anything else. Set means one fixed 32-bit value, and the reset cause must be 3; anything else is clear. It is set after the last check of `restart_task`, with no await before the reset, only if the image is confirmed and `SLOTS.is_switched()` is false. It needs its own flag, raised by the restart route (`firmware/esp32/src/reset_path.rs:95`), because `restart::request()` also serves the factory reset and updates.

A crash or a cut in the conversion, and the restart that ends it, leave the word clear: the next start converts nothing, reaches the network and takes another upload. That last restart also reloads the records, and judges afresh a map that a flash error made read-only. One attempt for each requested restart.

Just before its own restart, the image writes back the words of the hand-over note it took (`handover_note.rs`, `take`), if they were valid for this entry. Otherwise a controller put to sleep by Nova would read as paused externally.

The rest of the patch:
1. **Read.** A record of version 0x80 becomes the newest old layout of its kind (same bytes, I1); well-formed entries after the fixed part are skipped. So this image also survives the vehicle-data firmware, if it is installed directly and fails. The manager sees only old version numbers, so its write rules are unchanged.
2. **Write.** `storage::perform` passes the bytes through `to_baseline(kind, bytes)` if the record loaded for that kind was 0x80, before the mark as after. A kind that was absent or unreadable at start is also written in 0x80 when the storage held at least one intact 0x80 record and no intact earlier one. Any other kind is written as before. If `to_baseline` fails, `perform` returns false and never writes the old bytes. The test hooks use the same path.
3. **`to_baseline`.** From the newest old layout, only the version byte and the CRC change. Older layouts are decoded and encoded.
4. **Warnings.** From the envelopes alone, at every start: `storage_conversion_pending` while an intact record of an earlier format is left, and what blocks it, `storage_conversion_phase_count` or `storage_conversion_mqtt_texts`. Texts in English and French.

**Order: user, energy, MQTT, system, access point, credentials, installer last.** On a commissioned unit, a converted installer record thus means that nothing else is left. If the new firmware is installed too early, the gate stays closed, it is not marked, and the next restart brings back the transition image, which reads everything. Without an installer record, the credentials play that part: the new firmware finds them unreadable and is not marked. The new firmware needs no test of its own.

| Case | What happens |
|---|---|
| Damaged record (bad CRC, or given empty by the map) | Skipped, never rewritten: the rule of its kind applies. It normally blocks the mark, so nothing is converted |
| Valid CRC, but does not decode or compare | Nothing is written, the warning stays |
| Installer record of version 1 (phase count never chosen) | Nothing is written. Confirm the phase count in the limits page, then restart |
| MQTT record too long by a byte or two (F15) | Nothing is written. Shorten a text, then restart |
| Cut or flash error between two stores | Each record is old or new, and this image reads both, as does a corrected one |

It costs at most 1,740 B of the storage, so one sector erase, two at most. The start takes up to about 12 s more (calculated from F18: seven stores of 3 to 5 calls, two of them collecting with 18), under the 60 s of the watchdog; task 5.4 measures it. The charger is not driven meanwhile: no vehicle connected. The image is that of `m3-mqtt-discovery` plus 1 to 2 KB (estimate), under the gate.

**On each device:**
1. Save what the API reads of the settings, the energy total and the charger state. Update to the transition image.
2. Wait for its version and a confirmed image. If a warning names a blocker, correct it.
3. Restart with `POST /api/v1/installer/restart`. The unit restarts once more by itself. `storage_conversion_pending` must be gone, the settings and the state equal. If it stays without a named blocker, restart once more, then stop.
4. Restart once more and check that `storage_conversion_pending` is absent, then update. Wait for a confirmed image, compare again. The other slot now holds the transition image, which reads 0x80, so the automatic rollback works.

Every restart is made over the network; none needs the power cut. Only a new firmware installed before the conversion does (D5).

**No copy of the flash exists.** Until step 3, the old records are intact. After it, a fault can be corrected by another OTA as long as the PIN works. Worst case, credentials or map unreadable: the storage is erased over USB, the unit is commissioned again, passwords are typed again, and the energy total is set again only from the controller's own counter, which may differ from Nova's. An erased unit has no PIN and an access point with the public default password: the first person on it can set the PIN, so it is commissioned at once.

**USB, recovery only:** erase `otadata` and the first sector of the second slot, write the new firmware in the first, then a storage made by `nova-nvs`.

### D7. Room for the vehicle data

Decided here, built in `m3-vehicle-data`:
- The topics of the vehicle go in an eighth record kind, `Vehicle`, key 8. The MQTT record has no room: four topics more would need 882 B.
- `Keys` in `nvs-map/src/map/check.rs:55-69` is a `u8` set shifted by the key: key 8 needs a shift by `key - 1`, or a wider type.
- A new kind is not a format change. Its records wait for the image mark, as the MQTT kind did when it was added.
- One page of the map must hold the newest item of every kind. Eight kinds of 560 B do not fit (4,608 B for 4,088), so a limit per kind replaces the common one: MQTT, system and vehicle 560 B, user 384, the four others 128. That takes 2,704 B, calculated from `nvs-map/src/map.rs:213`.
- A charge limit by state of charge or range is an entry of the user record, with its unit, not a new variant of the session limit.

## Failure modes

| Step | Event | Result, and why it is safe |
|---|---|---|
| Any save | power cut | the old or the new record, never a mix: the record map is unchanged |
| Any save | write error | the existing rules: retried for the user record and a lower maximum, otherwise refused |
| Any save | restart or factory reset requested | the existing order: the Off first |
| Save of Off or a lower maximum during a trial | the image fails | the previous image reads both: they are in the fixed part |
| Save of a new option during a trial | the image fails | the previous image ignores it, then drops it (D3): a comfort setting only |
| Limits over an unreadable record during a trial | any | refused, nothing queued (D4) |
| Start | valid CRC, malformed entries | unreadable: user Off, installer 0 mA with the gate closed, credentials in recovery, MQTT disabled, energy at 0 with its warning |
| Start | record damaged | the same, for that record only |
| Start before the mark | unreadable user record | replaced at once by Off, 6 A and no schedule, as today: never deferred (F7) |
| Start | records of an earlier format only | read-only (D5): no charge, no write, no mark. An Off is applied, reported as not saved, and lost at the return to the previous image |
| Start | earlier and current records | the earlier ones unreadable, each by the rule of its kind |
| Transition image, trial | crash, hang, cut | nothing was converted: the previous image comes back with its storage |
| Conversion | crash, hang, cut, flash error | each record is old or new, both are read. The next start does not convert, so no loop (D6) |
| Conversion | Off, upload, factory reset, client | cannot happen: no task runs yet |
| Save in the transition image before its mark | the image fails | 0x80 stays 0x80 and an old record stays old; a first record is in 0x80 only on a converted storage. So the image that comes back reads what it read before |
| Converted storage, one slot or `otadata` damaged | the boot loader starts the image from before the transition | it finds every record unreadable: no charge, no login, no upload, and it may write an Off in the old format. Recovery over USB. The new firmware takes the slot of that image, which ends this case |
| New firmware installed before the end of the conversion | any | installer record unreadable: no charge, no mark, the transition image comes back |

## Invariants

- I1. The fixed part of every kind equals, byte for byte, the payload of the newest earlier layout (task 2.1).
- I2. Any byte sequence, valid CRC included, loads without panic to values in range (task 4.1).
- I3. Every kind except MQTT fits in 560 B with everything at its maximum (task 2.3).
- I4. On writable storage, an Off accepted at any time, before the mark included, is stored without waiting for the mark (task 3.1).
- I5. With intact records of an earlier format and none of 0x80 or above, no record is written or erased and the image is not marked (tasks 3.3, 6.1).
- I6. A start or the image mark alone rewrites no readable record (task 3.1).
- I7. In the transition image, whatever the cut, every readable record keeps its values, and a conversion leaves the installer record in 0x80 only if no other intact record is of an earlier format (task 5.2).
- I8. The transition image writes no converted record during its trial, nor after a power-on, a panic or a watchdog reset (tasks 5.2, 5.4).

## Rejected

- **Everything tagged, or CBOR**: larger, and a full MQTT record of today would no longer fit.
- **Appending fields without numbers**: simpler still, but an option could never be retired, and an unknown value in the middle could not be skipped.
- **Converting on a computer**: needs USB and a copy of the flash. The transition image needs neither.
- **Converting while the firmware runs**: records read again from the flash, retries, and an order to keep with Off, uploads and factory resets.
- **Converting after a power-on instead of a requested restart**: no RTC word, but it needs the power cut by hand, and any mains cut would start it.
- **Reading the old formats in the firmware for one more version**: it keeps what this change removes, for two devices.

## Risks

- Flash wear: the user record now always holds its schedule and its session limit, even when they are empty, and the installer record is always whole. Sector erases per write [L1, `tools/nova-nvs/tests/wear.rs`]:

  | Records written | Before | After | Bound of the test, before → after |
  |---|---|---|---|
  | User, with or without a temporary limit | 0.0062 to 0.0103 | 0.0076 to 0.0114 | 0.0110 → 0.0115 |
  | User, session limit | 0.0086 to 0.0092 | 0.0105 to 0.0112 | 0.0093 → 0.0113 |
  | User, session and temporary limits | 0.0124 to 0.0134 | 0.0135 to 0.0145 | 0.0135 → 0.0146 |
  | User, typical schedule | 0.0165 to 0.0178 | 0.0169 to 0.0181 | 20 years, unchanged |
  | User, largest schedule | 0.0357 to 0.0385 | 0.0360 to 0.0389 | 12 years, unchanged |
  | Energy, with the worst automation | 0.0100 to 0.0101 | 0.0109 | 0.0102 → 0.0110 |
  | Energy alone | 0.0118 | 0.0118 | 0.0120, unchanged |

  The bounds in years are for a change every second: 26 years at least with a typical schedule, 12.2 with the largest one.
- Image size: `release esp32` has a gate of 1,372,864 B, and the vehicle data comes next. The change should make the image smaller or leave it equal (estimate: 0 to -2 KB). Above +1,024 B, or with more static memory than before: stop and ask.
  Measured against `main` at 08df4e2d, the discovery change included; 85070004 is the revision that still reads the old formats and wrote `tests/l2/fixtures/nvs-old-formats.bin`:

  | Image | Before | After |
  |---|---|---|
  | `release esp32` | 1,358,112 B | 1,350,544 B |
  | `test esp32` | 1,393,600 B | 1,386,352 B |
  | `test esp32s3` | 1,419,280 B | 1,412,096 B |
  | Main stack of `release esp32`, above its 32,768 B floor | 416 B | 464 B |
- A firmware sent by mistake to a unit that was not converted: D5. No record is lost, but the unit needs a power cycle, and an Off chosen meanwhile is not kept.
