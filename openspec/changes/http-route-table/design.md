## Context

`dispatch` checks Host and Origin, then `route` finds the path (404), the method (405), checks the body length (413), the media type (415) and the `Authorization` length (401), and `build` makes a `Call`. User calls carry their parsed body; the others carry it `Gated`, readable only with the witness of the access check. That typing is the real protection, and it stays.

## Goals / Non-Goals

**Goals:** a reader finds everything about a route in one row and one `match` arm; the compiler finds a forgotten handler; the order of the refusals is written once and tested.

**Non-Goals:** the firmware upload, which streams its body and keeps its own path; the embedded UI, the captive answers and the upgrade of the event stream; the bodies and their rules; flash size. Splitting `call_path_router_service` (over 200 lines: framing, captive answer, buffers, upgrade, writing the answer) is a change of its own: its shape decides the static size of every HTTP task. Its steps are listed, in order, in the module doc.

## Facts

| # | Fact | Source |
|---|---|---|
| A1 | `Call::access` is used by tests only | `grep` of `crates/` and `firmware/` |
| A2 | `installer_path::answer` ends in `_ => NotFound` and `command_of` in `_ => None`, so a forgotten handler compiles today | source |
| A3 | `Call::Events` exists only when the request is an upgrade; without one the answer is 426 | `route.rs` `build` |
| A4 | A bad framing is answered 400 before the path is looked at, and the upload has its own order | `http.rs`, `firmware_update::admit` |
| A5 | The trial of the firmware half left the static RAM and the HTTP tasks of `release esp32` unchanged | `probe/http-json-size`, `3ab98dba` |
| A6 | `tools/check.sh` runs the seven `smoke-pr` tests on the emulator, none on these routes | `tests/l2/ci-run.sh` |

## Decisions

### D1 One row per method and path

```rust
get(b"/api/v1/state", |_| Ok(Call::GetState)),
put(b"/api/v1/installer/limits", |r| {
    installer(r, parse_installer_limits, InstallerCall::PutLimits)
}),
post(b"/api/v1/installer/restart", |r| {
    installer(r, parse_empty_object, Call::Restart)
}),
```

A path with no row is 404; a path with rows but none for the method is 405. The upload is `post(firmware_update::PATH, |r| guard::check_authorization_len(r.authorization).and(Err(ApiError::NotFound)))`: a wrong method stays 405, its path is written once, and an `Authorization` too long stays 401 as before, so the pinned test of D5 does not change; the firmware answers this path before `dispatch`. The rows of the user commands share one helper, `command(r, |body| Command::…)`. A test refuses two rows with the same method and path. Alternatives: a struct with an access field (written twice, in the row and in the type of the gate; six lines a row once formatted); a macro (harder to read and to search); a router crate (its own order of refusals).

### D2 Access is said once, by the constructor

`installer`, `claim_or_installer` and `before_session` check the length of `Authorization` (401) and give the call its body, closed behind the witness that the handler must present: a call that expects another witness does not compile. `installer` takes a `Call` or an `InstallerCall`, turned into a `Call` by `From`, so every gated row has the same form. A user route uses none and reads its body at once. The order stays 413, 415, 401. `Access` and `Call::access` go; the tests that used them check the kind of call instead.

### D3 Grouped calls, matched without a catch-all

`Call::Command(Command)` holds the charger's own command (`evse_core::charger::Command`), made in the row, so `command_of` goes; `Call::Installer(InstallerCall)` holds what `installer_path` answers. `Api::answer` matches `Call`, `installer_path::answer` matches `InstallerCall`, neither with a `_` arm. Restart and factory reset still return their token with the reply, held until the answer is written.

### D4 The call is routed once

Today every request that asks for an upgrade is routed twice. The routed call is now passed on to `answer`, called at one place in every image, so that the emulator runs the path of the release image. Test images ask their `/debug/` routes first (`debug_answer`); wrapping `answer` in a second async function cost them 2,784 B.

### D5 The behaviour is pinned before the change

Written first, on the present code, and passing unchanged after it:

- a host integration test with literal paths that uses `dispatch` only: every path with every method, HEAD and an unknown one, a query string, and each broken request (foreign Host, body too long, wrong media type, 81-byte `Authorization`, malformed body); it records the name of the call on success, the status and the code otherwise;
- an emulator test: every installer route without a session, then every GET and one harmless write per group with a session, since answers without a session cannot show two handlers exchanged.

## Failure modes

No acting step added; held token and cancellation unchanged.

| Failure | What happens |
|---|---|
| The body is cut short, or its length cannot be trusted | 400 before the routing, after the Host and Origin guard; the connection closes |
| The client goes away before the answer | the handler ends as before; nothing is held by the router |
| Client gone, or write failed, on a restart or factory reset | the token is dropped with the request and acts, as before |
| The upgrade of the event stream is refused | 426 without a handshake, 503 without a slot or memory; the slot is freed |
| A forgotten handler | does not compile (no `_` arm) |
| A gated route written without its gate | does not compile, or fails the test of `route/tests.rs` that asks every gated row for its 401 and its closed body |

## Risks / Trade-offs

- [A route becomes open by mistake] → the witness types, D5, safety review.
- [Two handlers exchanged] → distinct body types where there is a body; the emulator test with a session for the others.
- [Larger HTTP tasks] → static RAM and HTTP task size may not grow, on `release esp32` and `test esp32s3`; the build refuses an image without room for the main stack.
- [Function pointers in a table cost flash] → measured; up to 1,000 B more is accepted for the readability.
