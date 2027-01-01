# Proposal

## Why

The owner tests with a real vehicle only at the end, once Nova is complete enough to be installed on the owner's real chargers (owner decision 2026-12-16). The M1 changes were archived with their real-vehicle checks moved here, and so was `m2-phases-energy-meter` (owner decision 2026-12-20), so that they are not lost and form one list run before Nova is relied on to charge a car.

## What Changes

- A list of L3 checks on a real charger with a real vehicle, each naming the task it comes from, what to check and the pass criterion.
- No requirement changes (`skip_specs: true`): every check verifies behaviour already specified in `openspec/specs/`. A failed check opens a new change; it does not edit an archived one.

## Out of scope

- Checks that need no vehicle: they ran on the test charger, the dev boards or the emulator before the M1 changes were archived.
- Separate runs on a v9 controller: the owner states that 8.2.3 and 9.0 behave the same for Nova (2026-12-16).
