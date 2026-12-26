## Context

`embassy-sync`'s `CriticalSectionRawMutex` inlines `critical_section::acquire` and `release`. On the classic ESP32 these mask interrupts and take a lock shared by both cores, so each inlined copy is long. `with_config` and its two siblings are generic over the closure: lock, `RefCell` borrow and `None` check are copied per caller.

## Facts

| # | Fact | Source |
|---|---|---|
| A1 | `Mutex`, `Signal`, `Channel` and `Pipe` need only `RawMutex` | `embassy-sync` 0.8.0 |
| A2 | The critical section is re-entrant on one core, so a lock taken inside another works (`APPLIER` inside `with_config`) | `esp-hal` 1.3.0, `esp-sync` |
| A3 | `hold_handler`, the scheduler trace hooks and the closures given to `exclusive` take none of these locks; flash logs and hook notes come after the closure | read in the design review, checked again in 2.1 |
| A4 | Without core 1 (single layout) the flash call runs with interrupts masked | `flash.rs` |

## Goals / Non-Goals

**Goals:** 9,000 B or more off `release esp32`, no behaviour change, no measurable delay of the control turn.

**Non-Goals:** the locks inside dependencies (needs patched crates); the scope or number of the locks; the HTTP dispatch.

## Decisions

### D1 One raw mutex in the firmware crate

`raw_lock::CriticalSectionRawMutex` calls two `#[inline(never)]` functions around the closure. It keeps the name of the embassy type, so only import lines change. Alternative: patch `critical-section` or `esp-hal`: refused, a patched dependency to maintain.

### D2 The closure goes through `&mut dyn FnMut`

`with_config(f)` puts `f` in an `Option`, and one function that is not generic takes the lock and calls it once. The lock is held for the same work as before, and the result leaves by a local variable. A closure that did not run gives `None` (`busy` for `with_auth`), as today. The closure is moved twice more than before: what it owns (an MQTT or access-point password on its way to the record) can leave more bytes on the stack, the gap recorded under I13 of `m1-setup-network`. Callers that hold a secret pass it by reference where they can.

### D3 Never while the flash is off

`enter` and `exit` are in flash, like most code. While a flash call runs, core 0 is inside `critical_section::with` of `flash.rs` and runs only the esp-storage call, and core 1 spins in IRAM (`hold.rs`). Neither takes a lock of this crate. This is already the rule of `flash.rs` ("nothing else in that closure"), and an interrupt cannot break it: they are masked on core 0, and `hold_handler` is the running one on core 1. The `unheld` read mode of the test images leaves core 1 running during a read, with or without this change; it exists to reproduce that fault and is not in a release image. The rule is written at `enter`; the review checks every function reached from `exclusive` and `hold_handler`.

### D4 The flash calls keep `critical_section::with`

The calls of `exclusive` and `hold.rs` do not go through the new type. The other locks of `flash.rs` (`REGIONS`, `CORE1_WAKE`) do.

## Risks / Trade-offs

- [A lock taken while the flash is off: crash on the first uncached instruction] → D3, code review, L2 storage tests, L3 with settings saved during HTTP load.
- [Longer critical sections] → two calls each, estimated under 1 µs; the worst control turn is compared on a board, since the emulator's timing proves little.
- [`unsafe` in one more file] → 30 lines, a safety comment each; the workspace policy test stays green.
- [A compiler that merges or inlines otherwise later] → a size gain only, nothing depends on it.
- [More stack for the moved closures] → `main_used` and `control_used` compared before and after.

## Failure modes

| Failure | Result |
|---|---|
| Lock taken while the flash is off | crash and restart; excluded by D3 |
| Lock contended while core 0 asks core 1 to hold | core 1 spins on the lock, does not answer, the flash call is tried again, then refused with `IoTimeout`, as today |
| Lock inside a lock | the inner exit restores the outer state, as today (A2) |
| Panic inside a lock | the panic handler restarts the unit, as today |
