No `design.md`: one source replaces another inside the upload, and the API and the firmware do not change. Size: `tools/ui-size.sh origin/main` reported.

## 1. Web UI

- [x] 1.1 While `uploadFirmware` runs, read `/api/v1/state` one request at a time, 1 s after the previous one ended, and set the progress from `firmware_update`; stop with the upload; remove the `upload.onprogress` path. Check: tests for "Browser ahead of the charger", "State read fails during an upload", no read after the end (accepted, refused, aborted), and the progress back to 0 for the retry after `too_many_clients` [L1]
  Done: `watchUpload` in `api.ts` reads beside the upload (outside queue and health layer, 5 s bound per read); tests in `update.test.ts`.
- [x] 1.2 `npm run check`, `npm test`, `npm run build` (the committed `firmware/esp32/ui/` is rebuilt), the update e2e tests on chromium, and the UI size. Check: all pass, size recorded here [L1]
  Done: check, 948 tests, build and `update.spec.ts` on chromium pass; UI +100 B gzip (115,616 B, 3,168 B left).
- [x] 1.3 One code review by an agent that did not write the code. Check: no open finding
  Done: go with fixes, four mutations each caught by the tests. Fixed: "One HTTP request at a time" (spec and the comment of `api.ts`) now names the state reads during an upload, and the spec gives the pace as it is.
- [x] 1.4 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]
  Done: soak, ui, host, firmware and l2 pass (1,234 s); after it, only a comment of `api.ts` and these documents changed, and the built UI is identical.

## 2. Hardware (owner)

- [x] 2.1 Update a board from the page. The page of the version already installed does the upload, so the new bar shows from the second update. Check: the bar moves from 0 to 100 % during the upload [L3]
  Pass, reported by the owner on 2026-12-26 (image offered for the check: `release esp32` at `1edda6db`).
