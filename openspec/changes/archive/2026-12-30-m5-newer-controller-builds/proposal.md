## Why

On the owner's charger, updated to the controller firmware `9.4.3.core.lcd` (dev branch of `open_evse`, 2026-12-30), the Safety page says "Not available on this charger" for the eight checks, without a switch. The checks are all on: `$GE` shows none disabled. Nova reports a check as on only for a build whose suffix it knows, and 9.x renames its builds between versions: `.legacy` on `master`, `.core.lcd` in 9.4.3.

Read in the sources (`open_evse`, `origin/dev` cec56c5, not copied): 9.4.3 keeps the `$GE` flags and the `$FF` letters of the checks as Nova knows them, and compiles every check in.

## What Changes

- A controller is recognised by the three numbers its version starts with (`9.4.3`), whatever follows them: each check is on or off by its flags, with its switch on the Safety page. This holds for generation 10 and later too, read as generation 9.
- Cable detection and the reset of the fault counters are offered from generation 9 on, not on 9 only.
- As before: `.noWIFI` has no boot lock, generation 8 and older have neither the boot lock nor the over-current check, and a version that cannot be read reports only the checks that are off.
- The README names 9.x.

## Decisions

- Owner, 2026-12-30: Nova recognises a controller as long as its version starts with a number.
- Accepted with it: a later version that gives a flag another meaning (as 0x0040 did between 8 and 9), or leaves a check out, would show a wrong state until Nova is updated. Every switch is checked by a new reading, and a refused one says so. From generation 10 on, the "untested controller" event is still logged.

## `$SC <amps> V` in 9.4.3

9.0.0 lowered it to the saved maximum of the controller; 9.4.3 only to the hardware maximum, and still to the rating of the cable in states B and C. The saved maximum is one of the limits of Nova's own minimum, with one gap: right after an installer lowers that maximum, Nova puts back the current read before, for example 32 A after a maximum of 16 A. 9.0.0 cut it to 16 A, 9.4.3 would offer 32 A until the end of the resync. The maximum just written now bounds that frame too.

Not changed, because it needs no vehicle and a charger in Off: `$SL`, whose maximum of the other level is not known before it is read.

## Capabilities

### Modified Capabilities

- `controller-health`: which versions report a check as on.
- `rapi-link`: the current put back never exceeds the maximum just written.
- `rapi-protocol`: any text may follow the three numbers.
- `controller-settings`: cable detection and counter reset from generation 9 on.

## Safety impact

The put-back frame can only be lower than before. No gate and no limit reads a check as on. One text does: the confirmation of a controller restart leaves out "A charge stopped with the charger's button can start again" when the boot lock reads on, which is right for 9.4.3. On 9.x the API already accepted the commands behind the switches. On 10 and later, `$FF P` and `$FC` are now offered to an installer.

## Impact

`crates/rapi` (`typed.rs`, `link/variant.rs`, `installer.rs`, `link/installer.rs`), README. No API or page change.
