## Context

`dispatch` checks Host and Origin, then `route` finds the path (404), the method (405), checks the body length (413), the media type (415) and the `Authorization` length (401), and `build` makes a `Call`. User calls carry their parsed body; the others carry it `Gated`, readable only with the witness of the access check. That typing is the real protection, and it stays.

## Goals / Non-Goals

**Goals:** a reader finds everything about a route in one row and one `match` arm; the compiler finds a forgotten handler; the order of the refusals is written once and tested.

**Non-Goals:** the firmware upload, which streams its body and keeps its own path; the embedded UI, captive answers and event stream upgrade; the bodies and their rules; flash size.

## Decisions

### D1 One row per path and method

```rust
Endpoint { path: b"/api/v1/installer/limits", method: Get, access: Installer, build: |r| Ok(Call::GetInstallerLimits(gated(r, parse_none))) },
Endpoint { path: b"/api/v1/installer/limits", method: Put, access: Installer, build: |r| Ok(Call::PutInstallerLimits(gated(r, parse_installer_limits))) },
```

A path with no row is 404; a path with rows but not for the method is 405. The upload's row has no `build`: it keeps a wrong method at 405 and stays out of `dispatch`. Alternatives: a macro (shorter rows, harder to read and to search); a router crate (another dependency, and the order of the refusals would be its own).

### D2 The access rule is read from the row

`Call::access` is used only by tests: they look the row up instead. A test asserts for every row that an `Installer`, `Open` or `ClaimOrInstaller` row builds a gated call and a `User` row does not, so the table cannot promise a protection that the type does not give.

### D3 One match in the firmware

`Api::answer` matches every `Call` once. Commands go to `command_path`, installer resources to `installer_path::answer`, the others to their function. No `_` arm. `Call::Events` without an upgrade and any other impossible pair is written out with its answer of today. Restart and factory reset still return their token with the reply, held until the answer is written.

### D4 The call is routed once

Today an upgrade request is dispatched twice, once to see whether it is the event stream. It is routed once and the result is used by both.

### D5 The order is pinned before the change

A test written first, on the present code, walks every path with every method and a set of broken requests (foreign Host, long body, wrong media type, long `Authorization`, malformed body) and records status and code. It must pass unchanged after the change. On the emulator, one request without a session per installer route records the 401 or 409 before and after.

## Risks / Trade-offs

- [A route becomes open by mistake] → the `Gated` types, D2, D5, safety review.
- [Larger task futures from one big `match`] → the size of the HTTP tasks is recorded; the build refuses an image without room for the main stack.
- [Function pointers in a table cost flash] → measured; up to 1,000 B more is accepted for the readability.
