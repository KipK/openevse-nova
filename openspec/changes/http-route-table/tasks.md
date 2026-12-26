Base: `main` after `shared-json-codec`. The firmware half was tried on `probe/http-json-size`, commit `3ab98dba`.

## 0. Gate

- [ ] 0.1 Design review by a fresh `architect`. Check: no open high or medium finding

## 1. Tests first

- [ ] 1.1 On the present code: the host test of D5 (every path, every method, every kind of broken request) and the L2 list of answers without a session. Check: both pass before any other change [L1, L2]

## 2. Code

- [ ] 2.1 The endpoint table (D1, D2). Check: 1.1 passes unchanged; the row test of D2; one row given the wrong access makes it fail [L1]
- [ ] 2.2 One match in the firmware, the call routed once (D3, D4). Check: no `_` arm; clippy; `release esp32` and `test esp32s3` build; image size, static RAM and HTTP task size recorded [L1]

## 3. Reviews and checks

- [ ] 3.1 One code review, readability included, and the `safety-reviewer`. Check: no open finding
- [ ] 3.2 `tools/check.sh` on the final tree. Check: every job passes, the L2 list of 1.1 included [L1, L2]
