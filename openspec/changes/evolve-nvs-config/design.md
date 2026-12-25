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
| F13 | No device still holds a version-1 installer record | **unverified**: the converter stops on one (D6) |
| F14 | One host program can depend on both versions of the `config` crate, the old one as a git dependency at a pinned revision | **unverified**: task 5.1 tries it first; otherwise two programs |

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

Rules for whoever adds an option, checked in review:
- A number is allocated above the last one used in that record, and is never reused or given another meaning, unit or type.
- An entry never lowers the installer maximum, closes a permission gate, or grants or revokes access: that needs a new version. A comfort limit on a session (time, energy, state of charge, range) may be an entry.
- An entry stays valid whatever an older image changes in the rest of the record.
- The fixed part never changes, and its enums get no new variant: an older image would find the whole record unreadable. The fixed part holds what an older image must apply (for example Off), an entry holds the rest.

### D3. An older image drops the options it does not know

**Decision.** Unknown entries are skipped on read and are not written back. The first version of this proposal kept them through every edit.

**Why.** After the mark there is no automatic rollback of that image, and before it the MQTT, shedding and solar settings cannot be stored (F6). So an older image meets an unknown entry only if a new image stored it in the user, limits, system or access-point record during its first 30 s, and then failed. Keeping the bytes needs a store of up to about 3 KB of static memory (estimate), a size budget per record, and care in every write path.

**What is lost.** In that case, one comfort setting chosen during those 30 s goes back to its default at the next change. Going back by hand to an earlier firmware loses more options, and is not supported before publication.

**Adding it later** needs no new format: an entry carries its number and length, so an image can copy it without understanding it. As numbers only grow, the unknown ones are the last of the record. An image from before that addition would still drop them.

### D4. Before the image mark

All images from this baseline on write the same version, so the choice of a version by value goes away: a session limit, a schedule or a three-phase count is stored at once. What stays:
- the kinds the previous image knows (`ROLLBACK_KINDS`), and nothing of the MQTT kind before the mark;
- MQTT, shedding and solar changes refused, energy saves waiting;
- the Off never waiting.

One refusal becomes explicit (F8): before the mark, installer limits over a record found unreadable at start are refused with `ImageNotConfirmed`. Otherwise a new image with stricter rules would replace a record that the previous image still reads.

### D5. Storage from an earlier format

After loading the map, `storage.rs` looks for a record with a valid CRC, its own key and a version from 0x01 to 0x7F. If there is one, it logs it and calls `map.set_read_only()`. F2 and F3 give the rest: nothing written, no charge, no login or claim, no mark. A damaged record is not an old one and keeps the rule of its kind.

What this means for a unit that was not converted:

| Installed by | Result |
|---|---|
| OTA, any later version | The new image starts, writes no record, does not charge and is not marked. It has lost its Wi-Fi settings: it opens its own access point with the default password. It refuses a new upload, and a factory reset cannot finish. The next restart, a power cycle, brings back the previous image with all its settings |
| USB | The same state, with nothing to go back to. It stays until the storage is replaced over USB |

**Rule: no unit receives a firmware built after this change is merged before its storage is converted.**

### D6. Conversion of the two devices, on a computer

A throwaway program, outside the workspace and the firmware. It reads an image of the `nvs` partition, decodes each record with the `config` crate at the last revision that knows the old formats, encodes it with the new one into a blank image, reads that back and compares every field, absent records included.

It refuses the whole image if a record is unreadable, or if the installer record is of version 1: that one does not say whether the phase count was chosen. The installer then stores the limits on the device, and the reading starts again. So the new format needs no "defaulted" mark; only an unreadable installer record gives it.

It prints record names and results, never a value. Images hold secrets: they stay in `.local/backups/`, mode 0700, never committed.

On the device, with the owner, the controller powered off as `AGENTS.md` asks:
1. Check the hardware ID and the partition table. Read the whole flash: it is the way back, for this device only.
2. Convert its `nvs`.
3. Write the application in the first slot.
4. Erase `otadata` and the first sector of the second slot, so that no older image can start on the new storage.
5. Write the converted `nvs`, read it back, start.

A cut before step 5 leaves the state "USB" of D5, one during it a blank or damaged storage: no charge in either. Write it again.

### D7. Room for the vehicle data

Decided here, built in `m3-vehicle-data`:
- The topics of the vehicle go in an eighth record kind, `Vehicle`, key 8. The MQTT record has no room: four topics more would need 882 B.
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
| Start | one or more records of an earlier format | read-only (D5): no charge, no write, no mark |
| Conversion on the device | cut, wrong device | no charge until step 5 is done; the check of step 1 and the full copy of the flash |

## Invariants

- I1. The fixed part of every kind equals, byte for byte, the payload of the newest earlier layout (task 2.1).
- I2. Any byte sequence, valid CRC included, loads without panic to values in range (task 4.1).
- I3. Every kind except MQTT fits in 560 B with everything at its maximum (task 2.3).
- I4. An Off accepted at any time, before the mark included, is stored without waiting for the mark (task 3.1).
- I5. With a record of an earlier format present, no record is written or erased and the image is not marked (tasks 3.3, 6.1).
- I6. A start or the image mark alone rewrites no readable record (task 3.1).

## Rejected

- **Everything tagged, or CBOR**: larger, and a full MQTT record of today would no longer fit.
- **Appending fields without numbers**: simpler still, but an option could never be retired, and an unknown value in the middle could not be skipped.
- **Reading the old formats in the firmware for one more version**: it keeps what this change removes, for two devices.

## Risks

- Image size: `release esp32` has a gate of 1,372,864 B, and the vehicle data comes next. The change should make the image smaller or leave it equal (estimate: 0 to -2 KB). Above +1,024 B, or with more static memory than before: stop and ask.
- A firmware sent by mistake to a unit that was not converted: D5. Nothing is lost, but the unit needs a power cycle.
