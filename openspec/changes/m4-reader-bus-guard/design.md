# Design

## Facts

| Fact | Source |
|---|---|
| Reader fine just before the update, then `Bus(Timeout)` on every try, one every 5 s | log of the test charger, 2026-12-29 |
| Again after the update of 2026-12-30, still made by the old image: SDA high, SCL low, after three starts of Nova | log line added by this change |
| A bus error (status 00h) sets SI; while SI is set the chip holds SCL low; its firmware must set STO to recover; no timeout is given | PN532/C1 data sheet, §8.3.2.7, table 84 |
| esp-hal sends its STOP as soon as SDA is high, also in the middle of a byte | `ClearBusFuture`, `State::SendClock` |
| Freed by a power cut, not by a software restart of Nova nor of the controller | same |
| After each timeout esp-hal clears the bus: up to 9 clock pulses, then a STOP | `esp-hal` 1.3.0, `ClearBusFuture` |
| A reply is read in one transfer of 64 bytes, about 6 ms; the FIFO of the controller holds 32, so an interrupt must refill it midway | `pn532.rs`, ESP32 I2C |
| A sector erase runs with the interrupts of core 0 off, for tens of ms, about 330 times per update | `flash.rs`, `exclusive` |
| A step of PIN hashing keeps core 0 for about 68 ms, more than the 50 ms a transfer may last; the PIN is checked at the start of each update | `auth.rs`, `upload.rs`; code review, 2026-12-29 |
| The former firmware makes about 3 transfers per second; Nova makes several per poll, 4 polls per second | upstream `pn532.cpp`; `rfid.rs` |

**Not proven**: that a START or STOP in the middle of a byte is what blocked it; the line levels and the data sheet fit. Three places are known to cut one: the reset, the flash erase and the PIN hashing. All three wait for it here.

## Decisions

- **D1. One lock per transfer**, not per poll: a transfer lasts a few ms, a poll far longer. The reader is idle on the bus between two transfers. `firmware/esp32/src/reader_bus.rs` holds the lock; the driver's I2C is wrapped, so `badge-reader` does not change.
- **D2. Bounded for the others.** `quiet()` waits at most 250 ms: more than a transfer on a stuck line (100 ms) with the bus cleared before and after it (50 ms each). Past it the caller goes on.
- **D3. The restart** takes the lock after the log flush and keeps it through the last check and the reset. Not across the flush: a store under way needs it for its own writes. If it goes back to waiting, it gives the lock back.
- **D4. Flash writes and erases** take it after the control turn, for the one call. Reads do not: they last under 1 ms.
- **D5. PIN hashing** takes it for one step and gives it back before each yield, so the reader goes on between two steps.
- **D7. End a cut transfer at start** (`badge_reader::end_transfer`), on the pins, before the I2C controller takes them. SDA released, clock until nine released bits in a row (a reader that sent has found no acknowledge) or a low bit right after eight released ones (the acknowledge of a reader that receives), then a STOP. Harmless on an idle bus, under 1 ms.
- **D6. Line levels**, read once when the failure is logged, after the bus was cleared: a line still low is held by the reader.
- **D10. A transfer may last 100 ms**, 50 before: esp-hal answers a timeout with the early STOP above, so a healthy reader must never reach it, even when something else keeps core 0 busy.
- **D8. Fewer transfers** (owner, 2026-12-30): 500 ms between two polls; 30 ms before each read instead of a look at the status byte every 5 ms, since each read starts with that byte anyway. A reply is given up after 7 reads (210 ms, 200 ms before). This lowers the odds of a cut; D1 to D7 remove its known causes.
- **D9. A badge counts as removed** after 4 empty polls spanning 1400 ms: with 500 ms between polls the former rule (3 polls, 1000 ms) would count a held badge twice after 3 missed reads. A held badge now needs 4 missed reads in a row to count twice, 5 before. A badge taken away is seen removed after about 2 s, a little more with a late or failed poll.

## Failure modes

| Failure | Effect |
|---|---|
| Transfer never ends | restart, each flash call and each hashing step 250 ms later, then as before |
| Reader absent (NACK) | transfers end at once, no wait |
| Many erases (update) | polls slower; far below the 10 s after which the reader counts as failed |
| Panic, watchdog | the transfer is cut, then ended by D7 at the next start |
| Reset while Nova holds SDA low | may be a STOP in the middle of a byte before D7 can act: not covered; requested restarts are (D3) |
| Core 0 busy for more than 100 ms outside the three places | timeout, early STOP by esp-hal, reader maybe blocked until a power cut |
| SCL already held low | logged at start, 5 ms lost, only a power cut helps |

## Alternatives rejected

- The pace of the former firmware (one look per second, its result read at the next one): a badge would take more than 1 s to answer.
- Stopping the reader during an update: a badge could not stop a charge meanwhile.
