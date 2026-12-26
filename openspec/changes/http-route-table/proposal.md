## Why

The path of an HTTP request through the code is hard to follow. In `crates/api/src/route.rs` a route is described in five places: `ROUTES`, the `Route` enum, `Route::access`, `build`, and `Call::access`, which repeats the access rule by hand. In `firmware/esp32/src/http.rs` a routed call is offered to five handlers in turn, each giving back what it does not know, down to a final `_ => NotFound` that nobody should reach. Adding a route means editing all of them, and forgetting the last one compiles.

The purpose is readable code (owner, 2026-12-26). Size is not a goal: a trial of the second half alone gave 1,456 B and 81 lines less.

## What Changes

- One table row per method and path holds the function that builds the `Call`; the constructor it uses (`installer`, `claim_or_installer`, `open`, or none for a user route) is the only statement of who may call it. `Route`, `Access`, both `access` lists and the method matches of `build` go away.
- `Call` groups the charger commands and the installer resources in two enums of their own. Every `match` on them is without a catch-all: a new call without a handler does not compile.
- The `Served::Other` round trips of `reset_path`, `console_path` and `auth`, and `installer_path::is_installer_resource`, go away.
- No behaviour change: same paths, methods, access, order of refusals, statuses and bodies.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

None (`skip_specs`): no requirement changes.

## Impact

- `crates/api/src/route.rs` and its tests; `http.rs`, `auth.rs`, `reset_path.rs`, `console_path.rs`, `installer_path.rs` in the firmware.
- It decides who may call what: safety review of the code.
- Comes after `shared-json-codec`, which changes the same file.
