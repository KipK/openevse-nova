# Proposal

## Why

On 2026-12-29 the badge reader of the test charger stayed silent after an update of Nova. Every transfer timed out. Restarting the controller and Nova again did not help: only a power cut did. While the reader is silent no charge can start, from the app either. The former firmware never did this on the same charger.

The PN532 has no reset line on this hardware, so a reader that blocks its bus cannot be freed by software. What Nova can do is not to cut its transfers.

## What Changes

- A requested restart (updates included) waits for the end of the transfer under way with the reader, and no other transfer starts before the reset.
- A flash write or erase waits for it too, and transfers wait for the end of the flash operation.
- A step of PIN hashing (about 68 ms) waits for it as well: it runs at each login, PIN change, factory reset and start of an update.
- Every wait is bounded: a reader that never ends its transfer delays each one by 200 ms.
- When the reader is reported failed, the log also gives the level of both bus lines.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `rfid-access`: a transfer with the reader is not cut.

## Safety impact

- Who may start or stop a charge does not change.
- The store of an Off, and the restart after it, wait at most 200 ms more per flash operation, and only with a reader stuck in a transfer. The last check before the reset still runs with no `.await` after it.

## Out of scope

- A panic, a watchdog reset or a power cut: these still cut a transfer.
- Freeing a reader that already blocks its bus: a power cut stays the only way.
