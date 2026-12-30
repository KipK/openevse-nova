# Design

## Context

Start from the merged HTTP input and reader branches. Archive `m3-http-inputs` before syncing this change, since its route-table requirement is the base of this delta. Reconcile reset admission with `m4-physical-recovery` whichever lands first.

| Assumption | Evidence or probe |
|---|---|
| A route names its granting pages. A mixed document needs a narrow exception. | `crates/api/src/route.rs:4–20`, `m3-http-inputs/specs/api-auth/spec.md:5–18` |
| The ordinary request buffer cannot take a complete file. | `crates/api/src/guard.rs:9–10`, `firmware/esp32/src/http.rs:28–38,105–111,320`. File size, RAM and image cost unverified, probe 0.1. |
| System and MQTT share records with secrets. The system holds wake, LED and display choices. New source choices must be stored with their topics. | `crates/config/src/schema.rs:219–364`, `m3-http-inputs/specs/config/spec.md:81–108` |
| Atomicity covers one record. Safety gates cannot be optional entries. The normal installer and user formats must remain readable before image confirmation. | `openspec/specs/config-storage/spec.md:18–28`, `openspec/specs/config/spec.md:637–645`, `crates/config/src/formats.rs:71–83`. Temporary envelope unverified, probe 0.2. |
| One writer observes running user settings and serializes flash calls. The controller can sleep with no car. | `firmware/esp32/src/config_task.rs:1–50`, `openspec/specs/firmware-update/spec.md:166–191`. Admission races unverified, probe 0.3. |

## Goals / Non-Goals

Allow a repeatable transfer of settings across matching commissioned chargers. Keep owner-specific trust and circuit decisions on the target. A replacement board needs normal setup, access policy, broker and automation provisioning separately. No flash dump, credential import, controller writes or whole-database rollback.

## Decisions

### D1. A closed file schema

Define a dedicated allowlist in `api`, using the PUT shapes in the delta. `display_text` maps to `installer/display-text`. Freeze schema 1 with golden fixtures so future additions to those routes cannot change old files. Use the same typed validators as individual settings. Reject invalid UTF-8, unknown or duplicate members at any depth, incomplete shapes, trailing input and unsupported versions. Never construct the file from raw records or GET responses. Only export a commissioned, readable, fully saved snapshot, otherwise return 409 `restore_not_ready` or 503 `busy` for pending work. Encode outside locks. Use one coherent revision or retry on conflict.

### D2. Bounded transfer and review

Use one fallible shared workspace, authorized before reservation, released on every exit. Keep ordinary buffers and timeouts. Reject oversized bodies before allocating from their declared length. Limit encoded bytes to 8192, nesting to the schema and every string and array to its field bound. Authenticate again at admission. Return no-store and never log raw file bytes. `web-ui` compares the selected file with a fresh GET, and uploads the reviewed bytes only. Show every target value, including unchanged shedding and source choices, even if GET reports an interrupted restore. Explain that confirmation replaces settings saved by other clients since the comparison. Explain that topics may be private and plain HTTP requires a trusted network. An incomplete body or observed cancellation before admission releases the workspace without a write. After full reception a peer disconnect may go undetected. A lost response means an unknown outcome. Never replay in the background.

### D3. Reserve and validate

The configuration owner reserves the operation after decoding. Refuse busy or dirty state, including queued commands, pending configuration and unsaved decreases. Under that reservation check authorization, revocation generation, image confirmation, storage health, all merged sizes and circuit values on the same target snapshot. Preserve the target's full MQTT connection and network fields. Apply normal source, topic, range, schedule and shared-delay checks. Require Off in flash and on the control core, no active session, pending session write, Boost, temporary or session limit. Require a fault-free reading requested after complete upload in the current sync, at most 1000 ms old, in state A or asleep with EV-connected and relay-closed flags clear. Recheck immediately before the first write. Do not accept a disconnected or stale controller. The control core acknowledges the hold before a write can start. Do not hold a lock across an await. Never block heartbeat, emergency pause or Off.

The board reset admits through `Slots::submit_exclusive_at_board` (`m4-physical-recovery` D3). In that critical section a live restore refuses it, and its latch refuses a restore.

### D4. One commit point

Use the existing flash owner and record map in `config` and `firmware/esp32`. Reject sequential public PUTs since they expose partial settings. A second complete map would require more flash. Instead reserve a distinct installer envelope version for **restore pending** after image confirmation only. Carry the original circuit checks including voltage, protected by the record integrity check. Keep regular writes and final commit in the ordinary compatible format. Never weaken the before-mark assertions. A previous reader must initially close the installer gate on a pending envelope. This alone cannot prevent an older firmware from later commissioning over an unreadable record (config spec, “Unreadable installer record replaced”). Automatic rollback cannot introduce this condition because restore requires image confirmation. Refuse all OTA while pending. Document that a manual USB downgrade requires completing recovery or a full erase first. Probe the encoding before freezing it.

1. Store the pending envelope atomically in place of the ordinary installer record. A recognized pending envelope is a distinct readable state. It preserves the commissioned identity and circuit for retry alone, rejects ordinary commissioning and closes the installer gate before any user command or start on boot. A damaged envelope follows unreadable-installer rules.
2. Store the Off user record with the requested limit and schedule, system with the retained target network, MQTT with retained connection, then vehicle. Build from the new document and preserved fields on every retry. Fence normal stores and stale observations through restart. Never publish intermediate settings. Quiesce source intake and discard queued readings. On interrupted boot keep integration intake and ordinary changes disabled. Keep login, network recovery and the reset path available.
3. Replace the pending envelope last with the complete ordinary installer record carrying the original maximum and phases and the restored energy policies. This is the only commit. Respond and restart through the guarded path, even if the response fails. Until restart keep the hold. After boot require a separate command to leave Off. Use normal source expiry, retained-message and fallback rules on new input.

If any post-marker store fails, stop writing, release the active operation and expose recovery. Reboot may be used to re-read the authoritative record on ambiguous completion. In recovery retain Off and the persisted gate, accept a complete revalidated file for the saved circuit or an independent authorized reset. A retry preserves the original circuit throughout. A reset uses its own safe order including the input verifier. Read-only storage keeps its normal USB recovery. Never wait for a competing reset while holding the restore reservation.

## Risks / Trade-offs

The gate prevents charging on mixed records. Recovery may require the file again. A valid but misleading file can point at the wrong meter or disable shedding. Show the difference explicitly and require the installer to check sources before leaving Off.

| Step | Error or cut | Restart or competitor | Client gone | Stale or reordered input |
|---|---|---|---|---|
| Snapshot, decode, reserve | No write, old set | Reject overlap, reboot reads old | Abort on observed cancellation before admission | Reject changed auth or dirty state |
| Write inhibit | Old Off set or inhibited | Refuse until resolved | Owner finishes | Recheck fresh controller before handoff |
| Each payload write | Inhibit survives, retry whole file | Reject reset, OTA, settings and starts. Forced boot sees inhibit | Owner finishes | Ignore pre-restore snapshots. Link loss or plug-in keeps Off |
| Commit installer | Inhibited or complete in Off | Refuse until restart | Finish and restart | No old values can land after commit |
| Restart or recover | Read durable state. Unreadable records fail closed | Fresh reset or retry only after live writer ends | Re-read outcome after login | No pre-restart command or sample replay |

Test invariants: I1 only an authorized complete file can write. I2 no document changes credentials, circuit or access. I3 no cut enables charge on a partial set. I4 competing work never applies later. I5 no old observation overwrites the restore.
