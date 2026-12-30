# Proposal

## Why

On 2026-12-29 the badge reader of the test charger stayed silent after an update of Nova. Every transfer timed out. Restarting the controller and Nova again did not help: only a power cut did. While the reader is silent no charge can start, from the app either. The former firmware never did this on the same charger.

It came back on 2026-12-30 with the next update, and the log then showed SCL held low by the reader. The PN532 does that when a START or a STOP reaches it in the middle of a byte, until its own firmware clears the error. It has no reset line on this hardware, so software cannot free it. What Nova can do is not to cut its transfers, and to end properly one that a reset cut.

## What Changes

- A requested restart (updates included) waits for the end of the transfer under way with the reader, and no other transfer starts before the reset.
- A flash write or erase waits for it too, and transfers wait for the end of the flash operation.
- A step of PIN hashing (about 68 ms) waits for it as well: it runs at each login, PIN change, factory reset and start of an update.
- Every wait is bounded: a reader that never ends its transfer delays each one by 250 ms.
- At each start, before its first transfer, Nova clocks the byte under way to its end: this covers a panic, the watchdog and an older image.
- Nova looks for a badge every 500 ms instead of 250 ms, in 6 transfers instead of 10 or more: about 12 per second instead of 40 or more.
- A badge taken away counts as removed after about 2 s instead of 1 s. The guides say 3 s, and to hold the badge for a second.
- When the reader is reported failed, the log also gives the level of both bus lines.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `rfid-access`: a transfer with the reader is not cut; the time after which a badge counts as removed.

## Safety impact

- Who may start or stop a charge does not change.
- The store of an Off, and the restart after it, wait at most 250 ms more per flash operation, and only with a reader stuck in a transfer. The last check before the reset still runs with no `.await` after it.

## Out of scope

- A panic or a watchdog reset while Nova itself holds SDA low (a bit it writes, or its acknowledge of a byte it reads): letting go of the line can be a STOP by itself.
- Freeing a reader that already blocks its bus: a power cut stays the only way.
