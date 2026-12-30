# Proposal

## Why

Installers need to save the settings of Nova before an update or a board replacement, and put them back without retyping a schedule, source names and energy rules. A copied file must never set up a circuit, unlock a charger or log in to a service.

## What Changes

- The Firmware page gets two buttons, in English and French: **download** the settings as a JSON file, and **restore** them from such a file.
- The page builds the file from the settings resources that exist, and restores it through the same resources, one after the other. Nova gets no new route, record or state.
- Before a restore, the page compares the file with the charger, shows what will change and asks for a confirmation. It writes only what differs, with the charger in Off and on the same circuit.
- A restore that stops half-way says where. Choosing it again finishes it, since only what still differs is sent.

The first draft of this change had an atomic route on the unit, with a new format of the installer record and a recovery state. The design says why it was dropped.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: download, comparison, confirmed restore, partial results.

## Safety impact

A restore can change the meter that load shedding reads, its limits, or turn it off. It gives no authority that the installer does not have on the pages: every value passes the checks and the access rules of its own resource. The page asks for mode Off before it writes and stops if the mode changes, warns when load shedding goes off, lists each input that changes, and never leaves Off by itself. The circuit is compared, never written. Load shedding is written first when the file turns it on, last when the file turns it off. Design and safety reviews come before the implementation is merged.

## Out of scope

A backup or restore route on the unit. All-or-nothing restore. Network, broker, passwords, input token, access rules, badges, controller settings, counters, history, mode and running charge. Files of the upstream firmware (migration guide). Signed or encrypted files, remote or automatic backups.

## Impact

`web-ui` (one component on Firmware, one module, two locales), the guides in both languages, README. No Rust code, no API change. The gzip budget of the UI is the constraint: 1,288 B were left of 131,072 B, to be measured before the work.
