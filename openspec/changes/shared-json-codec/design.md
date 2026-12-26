## Context

`route::parse_*` decodes 23 body types with `serde_json_core::from_slice`; `render::json` and the WebSocket frames write with `to_slice`. Each body type costs a visitor, a field matcher and a map loop. The state and MQTT documents are already instantiated once: their cost is the per-field code.

Measured on the probe, cumulative, each step on top of the previous one: `heapless` 3,472 B; reader 38,880 B; writer 8,352 B. `serde-json-core` 0.7.0 alone: 0 B. Static RAM and task sizes: unchanged. The probe passed L1 only; it is the starting point of the code, not reviewed code.

## Goals / Non-Goals

**Goals:** 45,000 B or more off `release esp32`, the same answer to every body but the two refused texts, the same bytes in every document.

**Non-Goals:** a general JSON library; nested documents beyond the present bodies; the HTTP dispatch (1,456 B measured, and the order of the access checks has no host test); the record codec (postcard).

## Decisions

### D1 A reader driven by tables

A body is a list of fields: name, whether it is required, where the value goes (`&mut dyn Read`). One loop reads any object. Alternatives: keep the derives and mark them `#[inline(never)]` (the per-type code stays); a derive macro of our own (another crate to maintain). A `macro_rules!` keeps the struct and its table one text, so a field cannot be in one and not in the other.

### D2 A value is given out only when the whole body is good

The reader fills a value that starts as `Default`. `route` gets it only when the whole body has been read, with every required field present, no unknown or repeated field, and nothing after it. A default therefore never stands for a missing field. The default of `Mode` is `Off`, the value that does the least if this rule were ever broken.

### D3 What is accepted

As today: integers only, within the type, no leading zero, no fraction or exponent; a missing optional field differs from `null`; a required nullable field must be present; strings decoded by the present `decode`, with its bounds; an escape in a field name makes the name unknown. Refused from now on: a comma before the first item of a list, and a mode written as an object.

The loops are bounded by the body (1024 bytes) and every body has a fixed depth: the reader never recurses on what the sender chose.

### D4 Secrets

`SecretText` is still decoded in place and wiped on drop, a failure half-way included. `Text` and `SecretText` keep their redacted `Debug`. The reader keeps no copy and reports no text: a refusal is `None`, then 400 `invalid_body`.

### D5 A writer without failures

The serializer's error type has no value, so the derived code has no error path; running out of room is noted and told once at the end, as `BufferFull` today. A type that serde would refuse to write (`Error::custom`) cannot occur in our documents; it must not panic: the writer marks the document as not written. Kinds that no document has (floats, bytes, maps) are treated the same way.

### D6 `heapless` 0.9.4 everywhere

The firmware already links 0.9.4, so 0.8 is a second copy. Its serde form decides the bytes of the stored records: the present record tests must pass unchanged, and stored bytes written by the present release must decode to the same values.

### D7 How equality is shown

The present serde types stay in the test tree with `serde-json-core` as the reference. Random edits of every valid body give the same verdict and the same values with both, except the two texts of D3. Every document of the API is written with both and compared byte for byte.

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
