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
- No legacy OpenEVSE API compatibility, no manufacturer vehicle APIs. TLS (updates from GitHub, MQTT) ships **in v1**, language packs after it. OCPP 1.6J and TFT are **post-v1** (roadmap M6): don't implement them in v1 changes, but don't make choices that block them.
- One RAPI owner. Never send `$SC n M`, `$FF <safety> 0`, `$Z0`, `$FF E`, `$FC` outside explicit installer tools. No raw RAPI passthrough in production (the debug console sends only typed `ConsoleCommand`s: reads and bounded volatile sets, change `m1-debug-console` D1).
- Current caps are min-combined; permission gates are AND-ed. External data expires per source.
- Domain crates are `no_std` + `alloc` and must not depend on ESP-IDF.
- Nova's architecture is not constrained by upstream firmware choices. Kept for OTA switching only while it costs nothing: upstream partition tables and booting under the existing bootloader. Nova owns `nvs` and the FS partition (spec §21.7).
- State the verification level of every behaviour claim: L1 host, L2 emulated, L3 hardware. Never claim L3 without a human hardware report.
- **Archiving a change includes `README.md`**, in the same commit: add or correct its line in "What Nova does" if users see the change (one short line, linked to its guide, no test notes), take it out of "What comes next", and correct what the change made wrong elsewhere in that file (image size, repository layout, features).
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

- **Three review kinds, by an agent that did not write the work** (in addition to the coordinator's own fmt/clippy/test check):
  - *Design review* (functional and technical): a fresh `architect` challenges each new `design.md` + spec deltas before implementation (coherence with the plan and other changes, missing cases, feasibility on target: RAM, flash, latency). Runs before the `safety-reviewer` gate 0.1.
  - *Code review*: a read-only `rust-dev` (sonnet) reviews each implemented task group by default, a read-only `senior-dev` only for safety-path state machines (RAPI link manager, constraint resolver, comms loss) and concurrency, before it is committed as done: spec conformance, test oracles that really assert their scenario, panics/overflow on embedded, API shape, simplicity, `nova-rust` conventions.
  - *Safety review*: `safety-reviewer` on designs and diffs touching RAPI, current, authorization, energy.
- Give agents a narrow brief: the OpenSpec change name, task ids, files. Don't paste docs; point to sections.
- **Tests: each level once** (owner, 2026-12-22):
  - an implementer runs fmt, clippy and the tests of the crates it touched, not the workspace;
  - a reviewer runs only the tests its question needs (a mutation, a scenario), never the full suite;
  - the coordinator runs `tools/check.sh` once per merge to main, on the merged tree, before the push. It picks the CI jobs the change concerns, firmware link and L2 smoke included;
  - **small change** (owner, 2026-12-28), one that stays in one or two crates or files and changes no API contract, storage format or dependency: no full `tools/check.sh`. Before the push: fmt, clippy and tests of the touched crates, the L2 tests of the changed behaviour, and `firmware/esp32/build.sh release esp32` when the image changes. CI does the rest. In doubt, or before a merge of several task groups, the full check;
  - after the push, go on with the next task while CI runs, and read its result when it ends. Never push over a red `main` without the fix.
- **One review round per task group**, not per task: one code review, plus `safety-reviewer` when the group touches RAPI, current, authorization or energy. The implementer checks the fixes; a second round only for a high finding.
- **An agent silent for 45 min gets a look**: its worktree, its processes, a message; stop it if it is stuck.
- Escalate to the Opus agents only when it pays: `senior-dev` for subtle or safety-path code and for a second attempt after a sonnet agent failed; `architect` for decisions that span crates or milestones. Routine tasks stay on `rust-dev` / `esp-firmware-dev`.
- Don't delegate a lookup you can do in 1–2 tool calls.
- Shell output is compressed by RTK (global hook). Use `rtk gain` to check savings.
- **Waiting for a long job** (L2 suite, firmware build, CI): start it with the Bash tool's `run_in_background` and wait for the completion notification. Never poll with `until ! pgrep -f "<pattern>"`: the loop's own command line contains the pattern, so it matches itself and never ends (dozens of such loops were left running for hours). If you must poll, poll a file the job writes when it ends, e.g. `cmd > log 2>&1; echo "exit=$?" >> log` then `until grep -q "^exit=" log; do sleep 15; done`, with a `timeout` around the loop. Before your final report, stop any loop or process you started.
- **Clean up after yourself.** Before your final report, delete the scratch files and directories your own work session created and no longer needs (only those): copies of the tree, private `CARGO_TARGET_DIR`s, `git archive` extracts, temporary images, logs and scripts (keep only what your report points to, and say so). Never delete what you did not create, the shared `target/`, `.local/` or another agent's worktree. The session scratchpad is shared by every agent of the session: put your files in your own subdirectory (e.g. `<scratchpad>/<task-id>-<agent>/`), and delete only that subdirectory, never files at the scratchpad root or in another subdirectory. A build directory can take several GB; the disk is shared.

## Commands
Run from `openevse-nova/`. Host commands need `source ~/.cargo/env`; firmware commands also need `. ~/export-esp.sh` (toolchain pins: `spikes/TOOLCHAIN.md`).

| What | Command |
|---|---|
| Host format / lint / tests / docs (L1; what the `host` job of `ci.yml` runs) | `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps` |
| **Before a push** (not for a small change, see "Tests: each level once"): the CI jobs that the changed files concern, run locally (`--list` shows them, `--all` takes every one, or name areas: `soak host api relay ui firmware l2`); logs in `target/check/` | `tools/check.sh` |
| Installer-only commands (`InstallerCommand` + `InstallerGrant`, no cargo feature) and the workspace `unsafe_code` policy (L1; part of the host tests). Any line naming `unsafe_code` in a member `.rs` file outside the test's allowlist fails, comments included | `cargo test -p rapi --test unsafe_policy` |
| Web UI (L1: svelte-check, lints, contrast, tests; what the `ui` job of `ci.yml` runs; its `ui-e2e` job adds `npm run test:e2e -- --project=chromium`). `build` rewrites the committed `firmware/esp32/ui/` and prints the zlib-9 size line; `git diff --exit-code firmware/esp32/ui` must stay clean. Every UI change follows "Keeping the UI small" in `web-ui/README.md` and reports `tools/ui-size.sh origin/main` | `cd web-ui && npm ci && npm run check && npm test && npm run build` |
| Relay tests (L1) | `cd tools/nova-rapi-relay && .venv/bin/pytest -q` (create the venv per its README) |
| Build spike images (+ size report) | `spikes/fw-nostd/build.sh <esp32\|esp32s3> <tls\|notls>`, `spikes/fw-std/build.sh <esp32\|esp32s3> <tls\|notls>` → `dist/*.bin` and `*.merged.bin`; espflash prints `App/part. size` |
| Build the firmware (+ size gates: `release esp32` 1,572,864 B, every other image 1,769,472 B, the build fails above them; `build.rs` also fails above 134,144 B of gzipped UI). The task gate is `release esp32` and `test esp32s3` | `firmware/esp32/build.sh <release\|test\|emu> <esp32\|esp32s3> [--nvs <image>]` → `firmware/esp32/dist/nova-<kind>-<chip>.bin` (app image, the one OTA takes) and `.merged.bin` (for esp-emu) and the size line `app image: <n> B (gate ..., headroom ...)`. `test` takes `--version-suffix`, `--fail-boot`, `-- --features force-single-core\|force-hook-gate`; `emu` is esp32 only, esp-emu only, never flashed. `NOVA_LINT=1 firmware/esp32/build.sh <kind> <chip>` runs clippy for that kind. `firmware/esp32/check-guard.sh` checks that the forbidden feature combinations and an oversized image are refused (exit 0 = all refused). Details: `firmware/esp32/README.md` |
| `nova-nvs`: write or read the `nvs` partition image (records of a unit; L2 fixtures, bench, recovery; secrets only on stdin through `--secrets -`, never as arguments) | `cargo run -p nova-nvs -- provision --out nvs.bin --partition-table partitions/min_spiffs.csv [--fixture l2\|--installer-max-ma N ...]` and `cargo run -p nova-nvs -- inspect nvs.bin` (prints which records decode, never a value). Merge into an image with `build.sh ... --nvs nvs.bin`. Details: `tools/nova-nvs/README.md` |
| L2 suite on the firmware (esp-emu ↔ relay ↔ simulator; needs `esp-emu` on `PATH`, Docker, python ≥ 3.11) | `L2_CHIP=<esp32s3\|esp32> tests/l2/ci-run.sh nova <build\|pull\|smoke\|smoke-pr\|all>` (`all` = build, pull the pinned simulator image, `smoke`; `build` on `esp32s3` also builds every set-aside image the suite boots or uploads: single-core, hook-gated, fail-boot, release, the `test_ota*.py` images A, B, f, g, e and the fw-nostd foreign image; `esp32s3` builds and runs the `test` image, the whole suite, about 90 min with the OTA files; `esp32` the `emu` image, 13 radio-free tests; `smoke-pr` scenarios 1, 2, 3 and 6). `tests/l2/api_guard.sh [image]` is the API guard check (exit 0, not part of `ci-run.sh`). The long soaks (`NOVA_L2_SOAK`, `NOVA_L2_WEAR`) are manual and skip here. Details: `tests/l2/README.md` |
| Bench image with Wi-Fi/MQTT settings (L3 prep) | `cp spikes/bench.env.example .local/bench.env` (fill in, never committed), then `spikes/build-bench.sh <fw-nostd\|fw-std> [esp32\|esp32s3] [tls\|notls] [--fail-boot]` |
| L2 smoke of the frozen M0 spikes | `PATH=$HOME/.local/bin:$PATH tests/l2/ci-run.sh <fw-nostd\|fw-std> all` (details: `tests/l2/README.md`) |
| Update a unit by OTA (installer session + PIN; `?confirm=foreign-image` for a non-Nova image; L2: the host reaches a unit by its station address) | `T=$(curl -s -H 'Content-Type: application/json' -d "{\"pin\":\"$PIN\"}" http://<unit>/api/v1/auth/login \| jq -r .token)` then `curl -H "Authorization: Bearer $T" -H "Nova-Installer-Pin: $(printf %s "$PIN" \| base64)" -H "Content-Type: application/octet-stream" --data-binary @firmware/esp32/dist/nova-release-esp32.bin "http://<unit>/api/v1/installer/firmware"` → `202 {"project","version","foreign"}`, then the unit restarts. Details: `firmware/esp32/README.md` ("Over-the-air update"). Never against a unit you cannot reflash |
| Flash a board (L3, owner only, never the production EmonEVSE) | `espflash flash --chip esp32 --flash-size 4mb --partition-table partitions/min_spiffs.csv <elf>` (agents never run it; the owner's bench runs are in `m1-firmware-integration` group 9); on `openevse_wifi_v1` power the controller off first (the USB bridge shares GPIO1/3 with its RAPI line); 4 MB table `min_spiffs.csv`, 16 MB `openevse_16mb.csv` |
| OpenSpec | `openspec list`, `openspec validate <change> --strict`, `openspec instructions apply --change <change> --json` |

