# Tasks

Branch `m6-tls`, worktree `/home/alib/wt-nova/m6-tls`. Not merged to `main` before v1 is published.

## 0. Probes and reviews

- [x] 0.1 Host and link probes: chains of GitHub, buffer sizes, split messages, private authorities, image size, frames of the stack. Done 2026-12-31: facts A1 to A15, sources in `.local/probes/m6-tls-2026-12-31/`
- [x] 0.2 [L3] 4 MB dev board (v1.0, one core), throwaway image, 2026-12-31: each step timed, connections to GitHub Pages and `github.com`. A16, A17 and A23 to A26 filled in. Not done: a P-256 broker (no answer), the 16 MB board, a controller on the line; all three are in 4.1
- [x] 0.3 Design review by a fresh `architect`. Done 2026-12-31: four high findings (A20 to A22, length of one step), all folded into D1 and D1b
- [ ] 0.3b Second review before group 2, with the results of 0.2 and `crates/tls-client` on the published library (1.7). Check: no open high finding

## 1. `crates/tls-verify`

- [x] 1.1 [L1] RSA verification, PKCS#1 v1.5 and PSS. Check: Wycheproof vectors for 2048, 3072 and 4096 bits; a comparison with the `rsa` crate on random keys and damaged signatures; no panic on any key or signature bytes
- [x] 1.1b [L1] ECDSA P-384 verification on the same multiplication. Check: Wycheproof vectors for P-384 with SHA-384; a comparison with the `p384` crate on random keys and damaged signatures; points outside of the curve, zero and too large values; no panic on any bytes
- [x] 1.2 [L1] Algorithms for `rustls-webpki` (RSA, P-256, P-384) and the chain check: anchors, dates, usage, name or address. Check: each scenario of "The server is always verified" with a generated chain, and the real chains of GitHub Pages and `github.com` recorded as fixtures with a fixed clock
- [x] 1.2b [L1] D1b: one signature at a time, 5 at most. Check: forged chain of 4 names, a count of the signatures, a pause between two
- [x] 1.3 [L1] `crates/tls-client`, the reduced copy: order of the messages, records in clear, no panic, offered signatures, no name for an address. Check: each point against a hostile server, and a normal session with OpenSSL
- [x] 1.3b [L1] The verifier on it: borrowed chain, server key of at most 540 B, signature of the handshake. Check: copied certificate, wrong signature scheme, empty list, more than 4 intermediates
- [x] 1.4 [L1] The four authorities as subject and key, produced by a script from the certificates published by ISRG. Check: a test compares their SHA-256 key fingerprints with the published ones
- [x] 1.5 [L1] A hostile server that encrypts correctly: random, truncated, empty, repeated and reordered messages at each step, and random bytes, against the whole client. Check: no panic, one default-size run
- [x] 1.6 Review of the group by a read-only `senior-dev`, the RSA and P-384 code and the changes to the protocol line by line. Check: no open finding. First round 2026-12-31: no high finding, two medium (random bytes repeated by a caller, signatures refused), six low; all fixed the same day with tests (client 84, signatures 35)
- [x] 1.7 [L1] D1: `crates/tls-client` on `embedded-tls` 0.19.0, without the protocol copy. Kept: the verifier, the authorities, the named errors, the tests that still apply. Added: nothing sent before the proof of the key, 3 signatures at most. Check: the hostile server without certificate receives nothing; forged chain; OpenSSL; the two panics have a test marked as expected until 1.8. Done 2026-12-31: 1,018 lines instead of 2,234; the other tasks run between two records (D1b)
- [ ] 1.8 Next published version of `embedded-tls` with #215, #220 and #243 corrected. A dropped `read` then keeps the connection (`m6-mqtt-tls` D5). Check: the tests of 1.7 without any expected panic; reads dropped at each wait lose nothing; image size (A26). Needed before Nova is published with TLS
- [x] 1.9 Review of 1.7 by a read-only `senior-dev`. Check: no open finding. Done 2026-12-31: no way found to get data out before the proof; one medium finding, moved to `m6-mqtt-tls` D5 (its session needs 1.8), seven low ones corrected, five tests added

## 2. Firmware

- [ ] 2.1 `tls.rs`: one owner at a time, fallible allocations, handshake behind `dyn Future`, 15 s bound, named errors, abort and release on every exit. Check: `release esp32` and `test esp32s3` link; heap balance of A2 written in `heap.rs`
- [ ] 2.2 `build.sh`, `check-guard.sh`, `ci.yml` and `firmware.yml`: the new limits. Check: `check-guard.sh` refuses an oversized image of each kind
- [ ] 2.3 Test route `POST /debug/tls` (test images only): opens a connection to a given host with a given authority and reports the result, times, heap and stack. Check: 404 on a release image
- [ ] 2.4 Code review of the group. Check: no open finding

## 3. Emulator

- [ ] 3.1 [L2] A local TLS server with test authorities: each error of the spec, silent server, long chain, cut in the middle, low heap, 50 failures in a row. Check: scenarios of `tls-client`
- [ ] 3.2 [L2] Off, RAPI gap and stack during repeated handshakes, with three P-384 signatures and a P-384 key among them, on two cores and with the single-core image. Check: 1000 ms, 2000 ms, 24,576 B
- [ ] 3.3 `tools/check.sh` on the merged tree. Check: every job passes

## 4. Board

- [ ] 4.1 [L3] Owner, both dev boards, final image: the readings of 0.2 again through `/debug/tls`. Check: result noted here

## 5. End

- [ ] 5.1 Correct the study of 27 December and the roadmap M6. Archive with `README.md` in the same commit
