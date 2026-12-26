## Context

`embassy-sync`'s `CriticalSectionRawMutex` inlines `critical_section::acquire` and `release`. On the classic ESP32 these mask interrupts and take a lock shared by both cores, so each inlined copy is long. `with_config` and its two siblings are generic over the closure: lock, `RefCell` borrow and `None` check are copied per caller.

## Goals / Non-Goals

**Goals:** 9,000 B or more off `release esp32`, no behaviour change, no measurable delay of the control turn.

**Non-Goals:** the locks inside dependencies (needs patched crates); the scope or number of the locks; the HTTP dispatch.

## Decisions

### D1 One raw mutex in the firmware crate

`raw_lock::CriticalSectionRawMutex` calls two `#[inline(never)]` functions around the closure. It keeps the name of the embassy type, so only import lines change. Alternative: patch `critical-section` or `esp-hal`: refused, a patched dependency to maintain.

### D2 The closure goes through `&mut dyn FnMut`

`with_config(f)` puts `f` in an `Option`, and one function that is not generic takes the lock and calls it once. The lock is held for the same work as before, and the result leaves by a local variable. A closure that did not run gives `None` (`busy` for `with_auth`), as today.

### D3 Never while the flash is off

`enter` and `exit` are in flash, like most code. While a flash call runs, core 0 is inside `critical_section::with` of `flash.rs` and runs only the esp-storage call, and core 1 spins in IRAM (`hold.rs`). Neither takes a lock of this crate. This is already the rule of `flash.rs` ("nothing else in that closure"), and an interrupt cannot break it: they are masked on core 0, and `hold_handler` is the running one on core 1. The rule is written at `enter`; the review checks every function reached from `exclusive` and `hold_handler`.

### D4 `flash.rs` and `hold.rs` keep `critical_section::with`

They do not go through the new type.

## Risks / Trade-offs

- [A lock taken while the flash is off: crash on the first uncached instruction] → D3, code review, L2 storage tests, L3 with settings saved during HTTP load.
- [Longer critical sections] → two calls, well under 1 µs; the control turn's worst time of `/debug/stats` is compared before and after.
- [`unsafe` in one more file] → 30 lines, a safety comment each; the workspace policy test stays green.
- [A compiler that merges or inlines otherwise later] → a size gain only, nothing depends on it.
