# OpenEVSE Nova — agent guide

> Paths in this file are relative to `openevse-nova/`. The workspace root (`..`) holds this repo plus read-only reference repos; see `../AGENTS.md`. Run `openspec`, `cargo` and `git` commands from `openevse-nova/`.

Rust rewrite of the OpenEVSE WiFi ESP32 firmware. The ESP32 talks UART/RAPI to an unchanged
OpenEVSE controller that owns electrical safety. Owner speaks French: reply in French,
write code, specs and commits in English.

## Where things are
- `openspec/` — **source of truth for work**: `specs/` = what is built, `changes/` = proposals in flight. All feature work goes through OpenSpec (`/openspec-propose` → `/openspec-apply-change` → `/openspec-archive-change`).
- `.local/docs/openevse-rust-architecture-spec.md` — architecture (§21 overrides earlier sections).
- `.local/docs/audit-m0-existing-firmware.md` — verified facts (boards, RAPI, upstream algorithms). Prefer it over re-reading upstream code.
- `.local/docs/openevse-nova-emulation-testing-addendum.md` — test levels L1/L2/L3, emulator chain.
- `plans/` — milestones M0–M5 and open decisions.
- Sibling repos (workspace root) `../openevse_esp32_firmware`, `../open_evse`, `../OpenEVSE_Emulator`, `../esp-emulator` are **read-only references** (GPL: learn from them, don't copy code).

## Hard rules
- No legacy OpenEVSE API compatibility, no manufacturer vehicle APIs. TLS, OCPP 1.6J and TFT are **post-v1** (roadmap M6): don't implement them in v1 changes, but don't make choices that block them.
- One RAPI owner. Never send `$SC n M`, `$FF <safety> 0`, `$Z0`, `$FF E`, `$FC` outside explicit installer tools. No raw RAPI passthrough in production.
- Current caps are min-combined; permission gates are AND-ed. External data expires per source.
- Domain crates are `no_std` + `alloc` and must not depend on ESP-IDF.
- Nova's architecture is not constrained by upstream firmware choices. Kept for OTA switching only while it costs nothing: upstream partition tables and booting under the existing bootloader. Nova owns `nvs` and the FS partition (spec §21.7).
- State the verification level of every behaviour claim: L1 host, L2 emulated, L3 hardware. Never claim L3 without a human hardware report.
- YAGNI: smallest design that passes the OpenSpec scenarios. Run `/simplify` on non-trivial diffs before committing.

## Token / model routing
Main session (Opus) talks with the user, drives OpenSpec, coordinates agents and does final verification. Delegate the rest:

| Need | Agent | Model / effort |
|---|---|---|
| Find code, facts in reference repos or this repo | `explorer` | haiku / low |
| Run fmt, clippy, tests, size reports; summarise failures | `test-runner` | haiku / low |
| Implement OpenSpec tasks in host-testable Rust crates | `rust-dev` | sonnet / medium |
| ESP-IDF glue, FFI, sdkconfig, partitions, build or flash issues | `esp-firmware-dev` | sonnet / high |
| Svelte 5 web UI | `web-ui-dev` | sonnet / medium |
| Home Assistant integration (Python) | `ha-integration-dev` | sonnet / medium |
| Review diffs touching RAPI, current, authorization, energy | `safety-reviewer` | opus / high (read-only) |
| Cross-cutting design, OpenSpec proposal/design drafting or challenge, architecture review, runtime/storage/OTA/API decisions | `architect` | opus / high (writes specs/docs, no code) |
| Hard implementation: concurrency, safety-path state machines (RAPI link manager, constraint resolver, comms loss), memory/size problems, bugs a first agent failed to fix | `senior-dev` | opus / high |

- Give agents a narrow brief: the OpenSpec change name, task ids, files. Don't paste docs; point to sections.
- Escalate to the Opus agents only when it pays: `senior-dev` for subtle or safety-path code and for a second attempt after a sonnet agent failed; `architect` for decisions that span crates or milestones. Routine tasks stay on `rust-dev` / `esp-firmware-dev`.
- Don't delegate a lookup you can do in 1–2 tool calls.
- Shell output is compressed by RTK (global hook). Use `rtk gain` to check savings.

## Commands
Filled in during M0, once the workspace exists: build, test, flash, emulator, size.
