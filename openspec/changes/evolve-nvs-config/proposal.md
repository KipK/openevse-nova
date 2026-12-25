# Proposal

## Why

The stored settings are hard to read and rigid. To know what a record holds, a maintainer follows nested structures, version selection and conversions; each new option adds a layout and keeps every older one alive. The next optional setting should be one visible line that also says what an older image does with it.

## What Changes

- One module describes every stored record: a fixed part, then optional entries, each with its own number and default. Incompatible changes stay behind a format version.
- An image ignores the entries it does not know. It drops them at its next write of that record (design D3, agreed by the owner on 2026-12-25; the first version of this proposal kept them).
- **BREAKING** A new storage baseline. The firmware no longer reads, writes or migrates the earlier formats. Only two devices hold them, the test board and the test charger. A transition image, installed by a normal update, converts their storage in place; the new firmware follows. No USB is needed. The automatic rollback of a failed update works within the new baseline.
- No unit receives a firmware built after this change is merged before the transition image has converted its storage.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `config`: optional entries, one format per record, storage from an earlier format left alone; the older-format rules go away.
- `firmware-update`: what an unconfirmed image may write, and what an update does on a unit that was not converted.
- `local-api`: when limits are refused before the image mark, and when the phase count is marked defaulted.

## Safety impact

Off, the installer maximum, credentials recovery, energy accounting and the behaviour on an unreadable record are kept. An entry never carries, lowers, or changes the meaning of: Off, the installer maximum, the phase count, a load shedding limit, fallback or input (topic, unit, sign), a permission gate, or access. A comfort limit on a session is not such a setting.

## Impact

`crates/config`, one check in `firmware/esp32/src/storage.rs`, `tools/nova-nvs`, the text of `api/openapi.yaml`, tests; the transition image, on its own branch, never merged. Unchanged: the 560-byte limit, the seven record kinds, the record map, the partition layout, RAPI, control algorithms, UI.

Out of scope: text storage, going back by hand to an earlier firmware, an export command, any new setting. Vehicle data comes in its own change (design D7).
