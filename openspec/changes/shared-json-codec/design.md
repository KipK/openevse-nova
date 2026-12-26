## Context

`route::parse_*` decodes 23 body types with `serde_json_core::from_slice`; `render::json` and the WebSocket frames write with `to_slice`. Each body type costs a visitor, a field matcher and a map loop. The state and MQTT documents are already instantiated once: their cost is the per-field code.

Measured on the probe, cumulative, each step on top of the previous one: `heapless` 3,472 B; reader 38,880 B; writer 8,352 B. `serde-json-core` 0.7.0 alone: 0 B. Static RAM and task sizes: unchanged. The probe passed L1 only; it is the starting point of the code, not reviewed code.

## Facts

| # | Fact | Source |
|---|---|---|
| A1 | `serde-json-core` 0.6.0 and 0.7.0 read and write alike, so 0.7.0 is a valid reference for what ships today | sources compared (design review) |
| A2 | The WebSocket client frames and the MQTT commands have parsers of their own and do not use this reader | `ws.rs`, `mqtt/command.rs` |
| A3 | The serde form of `heapless` strings and vectors is the same in 0.8.0 and 0.9.4 | sources compared |
| A4 | `picoserve` 0.21.0 keeps `heapless` 0.8.0 in the firmware | `firmware/esp32/Cargo.lock` |

## Goals / Non-Goals

**Goals:** 45,000 B or more off `release esp32`, the same answer to every body but the two refused texts, the same bytes in every document.

**Non-Goals:** a general JSON library; nested documents beyond the present bodies; the HTTP dispatch (1,456 B measured, and the order of the access checks has no host test); the record codec (postcard).

## Decisions

### D1 A reader driven by tables

A body is a list of fields: name, whether it is required, where the value goes (`&mut dyn Read`). One loop reads any object. Alternatives: keep the derives and mark them `#[inline(never)]` (the per-type code stays); a derive macro of our own (another crate to maintain). A `macro_rules!` keeps the struct and its table one text, so a field cannot be in one and not in the other.

### D2 A value is given out only when the whole body is good

The reader fills a value that starts as `Default`. `route` gets it only when the whole body has been read, with every required field present, no unknown or repeated field, and nothing after it. A default therefore never stands for a missing field, with one exception, as today: an absent `use_retained` is `false`, the safe side. The default of `Mode` is `Off`, the value that does the least if this rule were ever broken.

### D3 What is accepted

As today: integers only, within the type, no leading zero, no fraction or exponent; a missing optional field differs from `null`; a required nullable field must be present; strings decoded by the present `decode`, with its bounds; an escape in a field name makes the name unknown. Refused from now on: a comma before the first item of a list, and a mode written as an object.

The loops are bounded by the body (1024 bytes) and every body has a fixed depth: the reader never recurses on what the sender chose.

### D4 Secrets

`SecretText` is still decoded in place and wiped on drop, a failure half-way included. `Text` and `SecretText` keep their redacted `Debug`. The reader keeps no copy of its own and reports no text: a refusal is `None`, then 400 `invalid_body`. A value that is moved can still leave bytes on the stack, the gap already recorded under I13 of `m1-setup-network`; this change neither closes nor widens it on purpose.

### D5 A writer that fails once

The error type is zero-sized. No step of the writer returns it: running out of room is noted and told once at the end, so the checks between the fields should compile to nothing (measured again in 2.1). `to_slice` fails when the room was short or when serde returned an error. `Error::custom` and the kinds that no document has (floats, bytes, characters, maps, tuple variants, `collect_str`) return or note the failure. Nothing in the writer panics.

### D6 `heapless` 0.9.4 everywhere

The firmware crate uses 0.9.4, so our crates bring a second copy of the same code (0.8.0 stays for `picoserve`, A4). Its serde form decides the bytes of the stored records: every kind of record written by the present release decodes to the same values, and those values give the same bytes again. The second half is what an automatic rollback needs: the present release reads what the new one wrote.

### D7 How equality is shown

The present serde types stay in the test tree with `serde-json-core` as the reference. Two tests compare them on every body type:

- member by member: from a body with all its members, nested ones included, each member is removed, repeated, set to `null` and given another type. This is what finds a wrong field table (`default` or `optional` in place of required), which random edits are too small to find;
- random edits, at the default number of cases, with one long run recorded in the tasks.

Values are compared by content, the redacted strings included: `Debug` hides them, so it cannot be the comparison. Both give the same verdict and values, except for the two texts of D3. Every document of the API is written with both and compared byte for byte.

## Risks / Trade-offs

- [A body read differently: a wrong mode or limit applied] → D2, D7, safety review; ranges stay checked by the charger and `config`.
- [A hand-written parser on input from the network] → no index, no recursion chosen by the sender, property tests on arbitrary bytes.
- [A reference that ages: new bodies have no serde twin] → a new body is tested by its own scenarios; the reference covers the bodies of today and may be removed later.
- [Buffer full in the middle of a document] → same error as today, compared at every length.

## Failure modes

| Failure | Result |
|---|---|
| Body cut, wrong or oversized | 400 or 413 as today, nothing applied |
| Required field missing | 400, no default used (D2) |
| Document larger than its buffer | `BufferFull`, as today |
| Update from the present release | stored records decode to the same values (D6) |
| Rollback to the present release | it reads the records written by the new one (D6); an unreadable user record would give Off and 6 A, an unreadable installer record a maximum of 0: safe, but the settings would be lost |
| Power cut during a write | unchanged: the record map and its order of writes are not touched |
| Request cancelled or connection lost | the reader and the writer have no `.await`: a body is read whole or not at all |
| Two requests at once | each reads its own buffer; nothing is shared |
