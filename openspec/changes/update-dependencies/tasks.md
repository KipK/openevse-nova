No `design.md`: no design choice. Each task is a commit of its own, so that one update can be dropped alone.

## 1. Rust

- [ ] 1.1 Read the changelog of each direct dependency that moves. Check: every breaking or behaviour change that concerns Nova is written here
- [ ] 1.2 Compatible releases in both lock files, `rtos-trace` 0.2.1. Check: workspace tests, clippy on `release esp32` and `test esp32s3`, size [L1]
- [ ] 1.3 `embassy-sync` 0.9.0. Check: one copy left in `release esp32`; signals and channels keep their behaviour by the changelog and the source; size and static RAM [L1]
- [ ] 1.4 `sha2` 0.11.3 and `hmac` 0.13.0. Check: known-answer tests of the PIN hash unchanged, a hash stored by the present release is accepted, the time of a login step on the target does not grow (L2 timing or `/debug/stats`), size [L1, L2]

## 2. Web UI

- [ ] 2.1 Every package but TypeScript. Check: `npm run check`, `npm test`, build, e2e on chromium, `tools/ui-size.sh origin/main`; an update that costs more than 500 B of the UI budget is reported to the owner [L1]
- [ ] 2.2 TypeScript 7. Check: `svelte-check` supports it by its documentation and `npm run check` passes with the same strictness; otherwise stay on the latest 6.x and record why [L1]

## 3. Reviews and checks

- [ ] 3.1 One code review; `safety-reviewer` on 1.4. Check: no open finding
- [ ] 3.2 `tools/check.sh --all` on the final tree. Check: every job passes [L1, L2]

## 4. Hardware (owner)

- [ ] 4.1 On the test charger: update to the image, log in with the present PIN, Wi-Fi and MQTT connected, a mode change from the page and one from Home Assistant, then 24 h of normal use. Check: no unexpected restart in the state document's uptime [L3]
