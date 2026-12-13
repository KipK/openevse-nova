# Proposal

## Why

Nova installs by OTA from upstream (m1-firmware-integration 9.6), but once running it cannot be updated or replaced without USB. The test EVSE has no USB access, so Nova → Nova updates and the way back to upstream must work over Wi-Fi first (owner Q2/QA; spec §21.7 item 4).

## What Changes

- Installer route `POST /api/v1/installer/firmware`.
  - Body: a raw app image (`application/octet-stream`, `Content-Length` required), streamed to the inactive slot.
  - Needs a session plus the installer PIN again (step-up, owner answer A).
  - One update at a time, with idle and total timeouts.
- Validation before the switch:
  - the header, chip and revision;
  - the segments, checksum and SHA-256;
  - the exact length, slot size and app descriptor;
  - a read-back of every sector.
- A non-Nova image (the way back to upstream) needs `confirm=foreign-image` and a fresh reading showing no vehicle connected (owner answer B).
- Writes go through the existing flash owner. Config stores are served between every two flash calls, so a user Off keeps the m1-config D6 bound.
- The switch writes the inactive `otadata` entry, then restarts whatever the client does. The healthy-start mark confirms a Nova image; bootloader rollback undoes one that does not.
- Additive API: `firmware_update` progress, `limits.controller_max_ma`, refusal codes.
- No third-party OTA crate (design D1).

## Capabilities

### New Capabilities
- `firmware-update`: receiving, authorising, validating and activating a firmware image over the local API, with the vehicle rule, the wear and control-stall bounds, and rollback.

### Modified Capabilities
None in `openspec/specs/` (nothing archived yet). In-flight capabilities are used as written; API additions are additive.

## Out of scope

- Signatures and anti-rollback (not planned, owner Q4).
- Pulling images from a URL.
- Importing upstream Wi-Fi settings (owner Q2).
- Repartitioning, flash encryption, secure boot.
- The UI page (Web UI change).
- Upstream → Nova (upstream's own `/update`).

## Safety impact

- Every update ends in a Nova restart, and the controller keeps its last current. A resync never pulses, so an image that resets before its first target cannot hold off the 6 A fallback. A Nova image may install during a charge, like the installer restart.
- Foreign images are refused unless no vehicle is connected, which is checked again just before the switch (design D5).
- Accepted residuals (owner answer C):
  - any installed image can disable the controller's self-tests and rewrite its stored maximum;
  - "Nova" is only an image label.
- An unconfirmed image writes no new record format, so a rollback reads every record.
- Flagged for `safety-reviewer` (task 0.4 and diff reviews).

## Impact

- `crates/nvs-map`: image parser, `otadata` switch, op plan and scheduling stepper. Adds `sha2`, already in the lockfile.
- `crates/api`, `crates/evse-core`, `crates/config`: admission, PIN step-up, codes and DTOs; the controller maximum; the record-format rule; `api/openapi.yaml`.
- `firmware/esp32`: the route, the `config` task branch, the switch and restart.
- `tests/l2`: scenario 13. L3 checklists, with 4 MB bench task 6.4 gating the test EVSE.
