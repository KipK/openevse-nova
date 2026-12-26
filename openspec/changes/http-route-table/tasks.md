Base: `main` after `shared-json-codec`. The firmware half was tried on `probe/http-json-size`, commit `3ab98dba`.

## 0. Gate

- [x] 0.1 Design review by a fresh `architect`. Check: no open high or medium finding
      Done 2026-12-26: go with fixes, all applied; the table and the grouped calls are the reviewer's shape.

## 1. Tests first

- [x] 1.1 On the present code: the host test and the emulator test of D5 (`tests/l2/test_api_routes.py`). Check: both pass before any other change; every row of `ROUTES` is in the host test [L1, L2]
      Done 2026-12-26 on the present code. `crates/api/tests/http_routes.rs`: 43 routes with every combination of nine faults,
      10 methods, queries, bounds; a call is named by its `Debug`, without the group around it and the word `Installer`, so the
      grouped calls of D3 keep their names less `Installer` (`PutInstallerLimits` becomes `PutLimits`). The coverage of `ROUTES`
      is a test in `route/tests.rs`. `tests/l2/test_api_routes.py`: 8 tests, 12 s, every route with a session and every
      installer route without one. Mutations of the present code, all seen: ten in `route.rs`, six in the firmware.
      To settle in 2.1: an 81-byte `Authorization` on `POST installer/firmware` is 401 in `dispatch` today, 404 with the row of
      D1. Nothing reaches it: the firmware answers this path before `dispatch`.

## 2. Code

- [ ] 2.1 The endpoint table (D1, D2). Check: the host test of 1.1 passes unchanged; one installer row built without its constructor does not compile or fails it; a duplicate row fails a test [L1]
- [ ] 2.2 The grouped calls and one match in the firmware, the call routed once (D3, D4); the steps of `call_path_router_service` in the module doc. Check: no `_` arm on `Call`, `Command` or `InstallerCall`; clippy; static RAM and HTTP task size do not grow on `release esp32` and `test esp32s3`, image size recorded; the emulator test of 1.1 passes unchanged [L1, L2]

## 3. Reviews and checks

- [ ] 3.1 One code review, readability included, and the `safety-reviewer`. Check: no open finding
- [ ] 3.2 `tools/check.sh` on the final tree. Then the full L2 smoke once, which `tools/check.sh` does not run (A6). Check: every job passes [L1, L2]
