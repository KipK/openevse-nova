# Design

## Context

Implement on the merged m3-mqtt-discovery tree, after its spec sync. Its D7 adds MQTT v5 with home_assistant and accept_commands. The post-discovery maximum case is 658 bytes, 98 over the 560-byte limit. In crates/nvs-map/src/map.rs the page assertion budgets seven maximum frames in 4088 bytes. The design keeps both constraints.

## Goals / Non-Goals

A reader should find each persisted setting, type, default or required status, and storage identity in crates/config/src/schema.rs. Adding a harmless optional field should require one schema declaration plus its behavior and tests. Existing business validation stays explicit. No generated source tree, heap allocation in config, new storage keys, in-firmware conversion or downgrade promise to pre-transition binaries.

## Decisions

### D1. One visible schema

Move the current record declarations into schema.rs, retaining validated constructors, secret wrappers and public re-exports. Keep domain types independent of wire order. Declare fixed fields in wire order with their units and constraints. For additions use a small local macro over named typed fields with literal IDs and default expressions. Generate the bounded read, size and write dispatch from that same list. Reject duplicate or reserved IDs at compile time. Keep retired IDs reserved. Demonstrate with two test schemas, without adding a product setting. Delete historical DTO chains, decoders, encoders and value-dependent version selection from the embedded dependency graph. A pinned pre-change host checkout supplies the old reader for the two test devices. Keep validation in validate.rs, scheduling in manager.rs and envelope handling in codec.rs.

### D2. Compact baseline and optional tail

Keep the existing key byte and CRC-32 LE coverage. Reserve version byte 0x80 as the first extensible major for each kind. Freeze the baseline payload at the latest post-discovery postcard layout for that kind (User 3, Installer 4, MQTT 5, others 1). Write one flat declaration per baseline. Check payload sizes using synthetic fixtures. Preserve enum discriminants and explicit field conversions. For Installer include a required phases_defaulted boolean to carry the source provenance supplied by the host. Accept a defaulted flag only with one phase and default shedding and solar. Continue counting a defaulted phase count as three for power limits. Use postcard prefix decoding to locate the tail before the CRC, never infer a baseline length from re-encoding normalized values.

Each optional entry is a nonzero u8 ID, a u16 little-endian byte length and exactly that many bytes of one postcard value. An empty tail costs zero. Check all arithmetic and bounds, reject duplicates with a 256-bit seen set and require complete consumption of known values. Accept any order. Skip unknown values without interpreting their bytes. Emit known non-default additions in ID order, then unchanged unknown entries in original order. Scope IDs to the record, including additions logically belonging to nested settings. Freeze defaults, units and wire types. An optional value must remain valid after every permitted edit of the older fields. Reject such a schema addition at review if this independence fails. Use another major for incompatible semantics, especially constraints and permissions. Never introduce a permission or secret as an ignorable flag. Restoring an opaque field after a broker change or credential rotation must never restore access.

Full tagging or CBOR maps would add overhead to the existing MQTT boundary cases. A frozen prefix preserves their exact sizes and avoids a second serialization library. The cost is that baseline fields cannot be reordered on wire. Golden vectors enforce this. Compare prefix bytes with historical fixtures without retaining duplicate current DTO chains.

### D3. Preserve unknown bytes on every ordinary edit

At load separate opaque entries from typed values into private bounded storage owned by ConfigManager per kind. Keep the aggregate budget explicit. Prefer one bounded arena with per-kind ranges if it reduces measured RAM. Never put bytes in Debug, logs, inspect output or public API values. Carry the retained slice through size checks, staging, retries, coalescing and encoding. A failed operation leaves the committed bytes intact. Invalidate retained data on successful erase, including factory reset, before reuse. Reboot reconstructs it from flash. Fresh provisioning starts empty. Existing-image edits in tools/nova-nvs must use the same path or refuse a lossy operation.

For each kind reserve the encoded maximum of all mandatory writes including the envelope before admitting extensions. Freeze each budget across the major and charge both known and unknown entries to it. Derive and test bounds for User (all slots, limit and Off), Installer (lower maximum), Energy and credential updates. Reject a tail outside that published per-kind budget as malformed. For MQTT use the actual full encoded size including retained bytes, with no static reservation for optional growth. Use the same length calculation before staging either half and during encoding, including for over_bytes. At 560 bytes there is no space for a non-default addition. No automatic truncation. Measure stack, static RAM and binary size before switching writers.

### D4. Transition and failure paths

Keep the existing per-kind validation, warnings and fail-safe behavior on corruption, unknown major or invalid data. Unknown optional entries are allowed only after the envelope passes integrity and key checks. Keep credential recovery, the defaulted-phase rule, and energy reconciliation. Stale measurements and communications loss retain the existing control policy and never trigger migration. Power loss during a save leaves one complete record through the existing RecordMap. No map changes to key coding, poisoning or collection.

Use one writer for fresh and confirmed saves. Recognize old envelope version bytes only to reject unsupported storage before scheduling any write, including erase and background energy saves. Never decode their payload. Reject mixed maps as a unit. Keep the installer gate closed, user Off and installer access in recovery. A pre-transition binary cannot be an OTA fallback for this cutover. Install a matching firmware and NVS pair with a known compatible boot target before trials. Later trials use the same major, including immediate Off and lower installer limits. Preserve unknown fields, existing MQTT refusal and restrictions on new record kinds until confirmation. Remove the numeric historical version comparison and obsolete projections from formats.rs and manager.rs.

### D5. Agent-operated handover on the host

Before retiring the old reader, pin the merged Discovery revision in a separate host checkout. Use its RecordMap and config decoder in an isolated offline helper. Export validated logical records into a private pipe to a host importer using the new codec and RamFlash. Keep the helper out of firmware and the normal build. The current nova-nvs inspect output, HTTP views with masked values and provision defaults cannot reproduce a complete unit. Do not infer missing secrets or reset a meter. Copy the stored PIN verifier and salt without recovering a PIN. Compare record presence and every field, including phase provenance, access state, secrets, temporary limits and timestamps, schedules, shedding, solar, MQTT flags and topics, and energy counters. Preserve absent records. Reject unreadable or lossy inputs.

The agent handles both backups before either device changes. Identify the test charger and test board independently by verified hardware ID and actual partition table. Exclude the production unit. With charging inactive and writes quiesced, capture fresh, consistent NVS snapshots and matching firmware recovery references. Save under separate private ignored .local/backups directories (0700, files 0600), with source revision, partition geometry and integrity digest. Never log secrets, pass them as arguments or commit dumps. Refuse mismatched targets, changed source, partial snapshots or ambiguous identity.

The agent restores each backup into a fresh matching NVS image and checks a full readback before deployment. Use the test board first. For group 6 only, the owner authorizes the agent to flash both test devices, including their matching NVS images and same-device recovery. Immediately before each flash, verify the connected hardware ID and partition table against the backup manifest. Follow the board-specific power and UART precautions in AGENTS.md. Install the matching pair without booting mismatched firmware and data. The agent verifies the device identity, readback and effective configuration after reboot with the owner, accounting for time progression. Stop on mismatch. Recover only with the original firmware and snapshot for that same device. Keep both backups private. No production operation and no generic remote import endpoint.

## Risks / Trade-offs

Check mandatory writes, RAM, stack and image size before deployment. Keep the existing size bound and accepted inputs. The first transition requires paired recovery media. A lost or stale backup cannot be reconstructed by the firmware.
