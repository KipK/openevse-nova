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
| F13 | One task writes the settings storage, one store at a time; a store in progress is the only thing an Off waits for | `firmware/esp32/src/config_task.rs`, `write_due`; `flash.rs`, module doc |
| F14 | The records can be read again from the map while the firmware runs | `nvs-map/src/map.rs`, `load`; used at start only today, so task 5.3 tests it |
| F15 | An MQTT record of version 3 or 4 of 559 or 560 B has no room for the two flags of version 5 | `m3-mqtt-discovery`, design D7 |
| F16 | The record versions held by the two devices | **not known**: the transition image reads every one released before 0x80 |
| F17 | A PIN login needs a readable credentials record, an upload a writable storage | `manager.rs:915-919`; main spec `firmware-update`, "Updates start only from a confirmed image" |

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
- An entry that cannot be encoded is left out of a write of the user record, as a session limit out of range is today (`manager.rs:530`). It never blocks an Off.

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

The patch:
1. It reads version 0x80 as the newest old layout of the kind: the bytes are the same (I1).
2. `to_baseline(kind, bytes)`: decodes any readable record and encodes it as 0x80. The manager is not changed.
3. The `config` task converts one record per turn, after every write that is due, once the image is marked. It reads the record from the flash, converts it, stores it. It looks again after the mark, after each start and after each store.
4. A kind already in 0x80 is written in 0x80. Any other is written as before, then converted.
5. A warning code, `storage_conversion_pending`, is in the state while an intact record of an earlier format is left.

**Order: user, energy, MQTT, system, access point, credentials, installer last. It stops at the first intact record it cannot convert.** So on a commissioned unit, a converted installer record means that nothing else is left. If the new firmware is installed too early, the installer record is still old: gate closed, no mark, and the next restart brings back the transition image, which reads everything. The user record goes first, so the new firmware has no reason to replace it with Off. The new firmware needs no test of its own.

| Case | What happens |
|---|---|
| Before the mark | It writes as the old image does: a failed transition image leaves storage that the previous one reads |
| Cut or restart at any point | Each store leaves the old or the new record, and it reads both. The rest is converted at the next start |
| Off | Written before the next conversion; it waits for one store at most, as today (F13) |
| Lower maximum | The same. If its write failed, it runs unsaved and is retried, as today |
| Installer record of version 1 (phase count never chosen) | Not converted, the warning stays. The limits page already asks to confirm the phase count; once stored, the conversion goes on |
| MQTT record too long by a byte or two (F15) | Not converted, the warning stays, until a text is shortened |
| Unreadable record | Never rewritten. It stays unreadable, by the rule of its kind, until its owner stores it again. If it blocks the mark, the previous image comes back and nothing was converted |

It costs at most 1,740 B of the storage (calculated), so one sector erase, two at most; the map already guarantees room for every kind at its limit. Its size is the one of `m3-mqtt-discovery` plus 1 to 2 KB (estimate), under the gate: no exception planned.

**On each device, with the owner, test board first:**
1. Note the settings pages and the energy total. Update to the transition image.
2. Wait until the state shows its version, a confirmed image, and no `storage_conversion_pending`: about one minute. If the warning stays, see the two cases above. Otherwise stop.
3. The hardware checks of `m3-mqtt-discovery` can be made here.
4. Update to the new firmware. Compare the settings and the energy total. The other slot now holds the transition image, which reads 0x80, so the automatic rollback works.

**No copy of the flash exists.** Until the mark, the previous image and its records are intact. After it, a fault in the patch can be corrected by another OTA as long as the PIN works. Worst case, credentials or map unreadable: the storage is erased over USB, the unit is commissioned again, passwords are typed again, and the energy total is set again only from the controller's own counter, which may differ from Nova's.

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
| Conversion | cut, restart, Off, error | D6: one record at a time, both formats read |
| New firmware installed before the end of the conversion | any | installer record unreadable: no charge, no mark, the transition image comes back |

## Invariants

- I1. The fixed part of every kind equals, byte for byte, the payload of the newest earlier layout (task 2.1).
- I2. Any byte sequence, valid CRC included, loads without panic to values in range (task 4.1).
- I3. Every kind except MQTT fits in 560 B with everything at its maximum (task 2.3).
- I4. On writable storage, an Off accepted at any time, before the mark included, is stored without waiting for the mark (task 3.1).
- I5. With intact records of an earlier format and none of 0x80 or above, no record is written or erased and the image is not marked (tasks 3.3, 6.1).
- I6. A start or the image mark alone rewrites no readable record (task 3.1).
- I7. In the transition image, whatever the cut, every readable record keeps its values, and the installer record is in 0x80 only if no other intact record is of an earlier format, a store made since then excepted until its own conversion (task 5.2).

## Rejected

- **Everything tagged, or CBOR**: larger, and a full MQTT record of today would no longer fit.
- **Appending fields without numbers**: simpler still, but an option could never be retired, and an unknown value in the middle could not be skipped.
- **Converting on a computer**: needs USB and a copy of the flash. The transition image needs neither.
- **Reading the old formats in the firmware for one more version**: it keeps what this change removes, for two devices.

## Risks

- Image size: `release esp32` has a gate of 1,372,864 B, and the vehicle data comes next. The change should make the image smaller or leave it equal (estimate: 0 to -2 KB). Above +1,024 B, or with more static memory than before: stop and ask.
- A firmware sent by mistake to a unit that was not converted: D5. No record is lost, but the unit needs a power cycle, and an Off chosen meanwhile is not kept.
