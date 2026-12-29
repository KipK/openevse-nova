# Design

## Facts

| Fact | Source |
|---|---|
| Reader fine just before the update, then `Bus(Timeout)` on every try, one every 5 s | log of the test charger, 2026-12-29 |
| Freed by a power cut, not by a software restart of Nova nor of the controller | same |
| After each timeout esp-hal clears the bus: up to 9 clock pulses, then a STOP | `esp-hal` 1.3.0, `ClearBusFuture` |
| A reply is read in one transfer of 64 bytes, about 6 ms; the FIFO of the controller holds 32, so an interrupt must refill it midway | `pn532.rs`, ESP32 I2C |
| A sector erase runs with the interrupts of core 0 off, for tens of ms, about 330 times per update | `flash.rs`, `exclusive` |
| A step of PIN hashing keeps core 0 for about 68 ms, more than the 50 ms a transfer may last; the PIN is checked at the start of each update | `auth.rs`, `upload.rs`; code review, 2026-12-29 |
| The former firmware makes about 3 transfers per second; Nova makes several per poll, 4 polls per second | upstream `pn532.cpp`; `rfid.rs` |

**Not proven**: that a cut transfer is what blocked the reader. Three places are known to cut one: the reset, the flash erase and the PIN hashing. All three wait for it here, and the line levels in the log will tell more if it happens again.

## Decisions

- **D1. One lock per transfer**, not per poll: a transfer lasts a few ms, a poll far longer. The reader is idle on the bus between two transfers. `firmware/esp32/src/reader_bus.rs` holds the lock; the driver's I2C is wrapped, so `badge-reader` does not change.
- **D2. Bounded for the others.** `quiet()` waits at most 200 ms: more than a transfer on a stuck line (50 ms) with the bus cleared before and after it (50 ms each). Past it the caller goes on.
- **D3. The restart** takes the lock after the log flush and keeps it through the last check and the reset. Not across the flush: a store under way needs it for its own writes. If it goes back to waiting, it gives the lock back.
- **D4. Flash writes and erases** take it after the control turn, for the one call. Reads do not: they last under 1 ms.
- **D5. PIN hashing** takes it for one step and gives it back before each yield, so the reader goes on between two steps.
- **D6. Line levels**, read once when the failure is logged, after the bus was cleared: a line still low is held by the reader.

## Failure modes

| Failure | Effect |
|---|---|
| Transfer never ends | restart, each flash call and each hashing step 200 ms later, then as before |
| Reader absent (NACK) | transfers end at once, no wait |
| Many erases (update) | polls slower; far below the 10 s after which the reader counts as failed |
| Panic, watchdog | not covered, as before |

## Alternatives rejected

- Fewer polls, as the former firmware: lowers the odds only, and a badge would answer later.
- Stopping the reader during an update: a badge could not stop a charge meanwhile.
