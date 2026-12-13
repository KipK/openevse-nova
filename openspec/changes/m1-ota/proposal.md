# Proposal

## Why

Nova installs by OTA from upstream (m1-firmware-integration 9.6), but once running it cannot be updated or replaced without USB. The test EVSE has no USB access, so Nova → Nova updates and the way back to upstream must work over Wi-Fi first (owner Q2/QA, 2026-12-09; spec §21.7 items 4, 4b).

## What Changes

- Installer route `POST /api/v1/installer/firmware`.
  - Body: a raw app image (`application/octet-stream`, `Content-Length` required), as upstream's `/update` takes, streamed to the inactive slot.
  - One update at a time. A disconnect aborts it.
- Validation before the switch:
  - the header, chip and revision;
  - the segments, checksum and SHA-256;
  - the exact length, the slot size and the app descriptor;
  - a read-back of every written sector.
- A non-Nova image (the way back to upstream) is accepted only with `confirm=foreign-image`, and never while the controller charges or its state is unknown.
- Writes go through the existing flash owner (paced, behind pending config stores), so a user Off is still stored within the m1-config D6 bound.
- The switch writes the inactive `otadata` entry (state New), then restarts. The existing healthy-start mark confirms a Nova image; bootloader rollback undoes one that does not confirm.
- An additive `firmware_update` progress field and new refusal codes in `api/openapi.yaml`.
- No third-party OTA crate (design D1).

## Capabilities

### New Capabilities
- `firmware-update`: receiving, validating and activating a firmware image over the local API, with the charging rule, wear and control-stall bounds, and rollback.

### Modified Capabilities
None in `openspec/specs/` (nothing archived yet). In-flight `firmware-runtime`, `config-storage`, `http-server`, `local-api`, `api-auth` and `config` are used as written; API additions are additive.

## Out of scope

- Signatures and anti-rollback (not planned, owner Q4; options recorded in design D3).
- Pulling images from a URL.
- Importing upstream Wi-Fi settings (owner QB; follow-up change recommended).
- Repartitioning, flash encryption, secure boot.
- The UI page (Web UI change).
- Upstream → Nova (upstream's own `/update`).

## Safety impact

- Every update ends in a Nova restart. The controller keeps its last current, bounded by its own maximum.
  - A resync never pulses the heartbeat, so a crash-looping image cannot hold off the 6 A fallback.
  - A Nova image may install during a charge, like the existing installer restart.
  - A foreign image is refused while charging or when the state is unknown: what upstream does next is not Nova's to bound (design D5).
- Each of the roughly 230–500 erases holds core 1 for one operation, as config stores do.
- Installer-only, Bearer-authenticated; the media type forces a CORS preflight.
- Flagged for `safety-reviewer` (task 0.2 and diff reviews).

## Impact

- `crates/nvs-map`: the image parser, the `otadata` switch entry and the op plan. Adds `sha2`, already in the lockfile.
- `crates/api`: admission, codes and DTOs; `api/openapi.yaml`.
- `firmware/esp32`: the route, the `config` task branch, the switch and restart.
- `tests/l2`: scenario 13. L3 checklists for the 4 MB board and the test EVSE.
