## Why

Reading and writing JSON is the largest block of our own code in the image: serde generates a parser per request body and per document. A probe (`probe/http-json-size`, `release esp32`, 2026-12-26) measured 50,704 B less with one shared reader, one shared writer and our crates on the `heapless` version that most of the firmware uses. The flash is needed for TLS, the installer area and the session history.

## What Changes

- Request bodies are read by one shared reader driven by a table of fields per body, in place of `serde-json-core` and derived `Deserialize` types (38,880 B).
- Documents are written by one shared serializer behind the present `Serialize` derives (8,352 B). The bytes written do not change.
- `rapi`, `evse-core`, `config` and `api` use `heapless` 0.9.4, which the firmware crate already uses (3,472 B). The stored records do not change.
- `serde-json-core` leaves the firmware. Version 0.7.0 stays a test dependency, the reference of the comparison tests.
- Two texts accepted today are refused with 400 `invalid_body` (owner, 2026-12-26): a list that starts with a comma (`[,"a"]`), which is not JSON, and a mode written as an object (`{"mode":{"off":null}}`), which is not in the contract. No known client sends them.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `local-api`: "Requests are strict and bounded" gets a scenario for each of the two texts.

## Impact

- `crates/api` (`json.rs`, `dto.rs`, `route.rs`, `render.rs`, `ws.rs`), the four `Cargo.toml` files, both `Cargo.lock` files.
- The reader decodes the mode, limit, Boost, schedule and installer bodies: safety review of the design and of the code.
- Not touched: the order of the refusals, authorization, bounds and ranges, answers, MQTT topics and payloads, RAPI, the stored format.
