# Tasks

Branch `m6-tls`, worktree `/home/alib/wt-nova/m6-tls`. Merged to `main` before v1: the owner wants the first release to have TLS (2026-12-31).

## 0. Probes and reviews

- [x] 0.1 Host and link probes: chains of GitHub, buffer sizes, split messages, private authorities, image size, frames of the stack. Done 2026-12-31: facts A1 to A15, sources in `.local/probes/m6-tls-2026-12-31/`
- [x] 0.2 [L3] 4 MB dev board (v1.0, one core), throwaway image, 2026-12-31: each step timed, connections to GitHub Pages and `github.com`. A16, A17 and A23 to A26 filled in. Not done: a P-256 broker (no answer), the 16 MB board, a controller on the line; all three are in 4.1
- [x] 0.3 Design review by a fresh `architect`. Done 2026-12-31: four high findings (A20 to A22, length of one step), all folded into D1 and D1b
- [x] 0.3b Second review before group 2. Done 2026-12-31: five high findings, four folded into D4, D7 and D11, the fifth (time to store an Off, D1b) is 0.4
- [x] 0.4 Owner: the time to store an Off while an encrypted connection opens (D1b). Accepted 2026-12-31: 2000 ms, core 0 kept at most 1200 ms; written in the specs `tls-client` and `config`. `safety-reviewer` reads it with 2.4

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
- [ ] 1.8 `embedded-tls` from the owner's fork, pinned at `4ba4355` (D1): `main` with #215 and #220, and the empty record corrected (#243, by #245). A dropped read, write or flush then keeps the connection: `poll()` of `minimq` does all three, for its PINGREQ too (`m6-mqtt-tls` D5). Check: the tests of 1.7 without any expected panic; no expected failure left in `test_tls_client.py`; each call dropped at each wait loses nothing and sends nothing twice; image size (A26), `release esp32` at most 1,560,864 B, so that `m6-mqtt-tls` still fits: above it, **stop** (`m6-mqtt-tls` 0.3). Needed before Nova is published with TLS. Prepared 2027-01-01 on its `main`: the crypto drivers come from a crate of ours, the `rsa` crate is replaced by a stub, `TlsConnection` no longer ends on a dropped call, the stack is added up again with `p256` 0.14 (3,552 B more)
- [x] 1.9 Review of 1.7 by a read-only `senior-dev`. Check: no open finding. Done 2026-12-31: no way found to get data out before the proof; one medium finding, moved to `m6-mqtt-tls` D5 (its session needs 1.8), seven low ones corrected, five tests added

## 2. Firmware

- [x] 2.1 Stack of the update's path added up first: 23,616 B, two intermediates at most (D5). Then `tls.rs` as in D7, compiled with `test-hooks` only. The generator gets a purpose of its own (`rng.rs`: the table `FIRST` grows with it), and the comment of the socket slots in `net.rs` names the shared one. Check: `test esp32` and `test esp32s3` link, `release esp32` is unchanged in size and static RAM; the static RAM of the test image is balanced in `heap.rs`; the size of the handshake's box written in D4. Done 2026-12-31: `test esp32` 1,577,216 B, handshake box 1,776 B, update path 23,616 B of stack by addition; release images unchanged
- [x] 2.2 `build.sh`, `check-guard.sh`, `firmware.yml` and `nightly.yml`: 1,769,472 B for test and emulator images, the release limit unchanged. Check: `check-guard.sh` refuses an oversized image of each kind. Done 2026-12-31; `check-guard.sh` run whole, 26 checks
- [x] 2.3 Test route of D11, with its test authorities. Check: 404 on a release image; with MQTT connected, 20 openings without a reset, and MQTT comes back after each. Done 2026-12-31 on the emulator: 20 of 20 with MQTT back, 404 on `release esp32s3`
- [x] 2.4 Code review of the group, and `safety-reviewer` for the reader's bus and the time of an Off (0.4). Check: no open finding. Done 2026-12-31: one high finding in both reviews, the reader's bus held while the network was waited for (an Off and the badges delayed up to 15 s); corrected and shown on the emulator with a server that stops acknowledging: Off stored in 46 ms, badge read in 0.36 s. The rest corrected, or written in `m6-github-update` and `m6-mqtt-tls` (bounds on the openings)

## 3. Emulator

- [x] 3.1 [L2] `test_tls_client.py` against a local TLS server: each error of D7, silent server, network lost, long chain, cut, low heap, second connection, a server that stops acknowledging, 50 failures in a row. Done 2026-12-31 (esp32s3): 41 pass, 7 expected failures, all from `embedded-tls` 0.19.0 (D1): restarts, and unexpected messages passed over. The Off is stored in 236 ms and a badge read during the outage; the heap is the same after 50 failures. The two cases with a network namespace run by hand only (`NOVA_L2_TLS_STALL=1`)
- [x] 3.2 [L2] `test_tls_timing.py` and `test_tls_series.py`, on two cores and with the single-core image, two event streams, broker, simulated reader and controller. Done 2026-12-31 (esp32s3): an Off whose store collects is stored in 1,594 ms at most on two cores, 1,482 ms on one; RAPI gap 1,037 ms; core 0 kept 509 ms in one go; main stack 23,460 B of 24,576 B; no transfer of the reader cut. The emulator computes these curves faster than the board (about 0.8 s for a handshake against 1.28 s): 4.1 decides
- [x] 3.2b [firmware, L2] The handshake waits for a store of the user (D1b), after the first readings of 4.1. Check: an Off given at the start of an opening is stored before the certificates are verified, the connection still opens, a store that keeps failing holds it 2,000 ms at most; `test_tls_timing.py` passes. Done 2026-12-31: 743 to 849 ms at the start of an opening, 1,352 ms during the certificates (1,594 before). An Off whose packets are sent again by the client reaches the unit late: no wait sees it, 4.1 reads both times
- [x] 3.3 `tools/check.sh` on the merged tree. Check: every job passes. Done 2027-01-01 on `56eabd1e`, with `m6-github-update` up to its group 5

## 4. Board

- [ ] 4.1 [L3] Owner, both dev boards, test image with `/debug/tls`, the controller simulated by `bench_controller.sh`: the readings of 0.2 again with 2,048 B of TCP reception; Off during a P-384 handshake (timed from the start of the ClientHello, all P-384, with a store that collects), RAPI gap, time in one go, stack. Check: the bounds of the spec, result noted here and in A17. First readings, 2026-12-31, 4 MB board, by an agent (commit 7bbfe66): core 0 895 ms in one go, RAPI gap 1,093 ms and main stack 24,160 B within the bounds; handshake 1,456 ms (median) with P-384, 542 ms with GitHub Pages; **Off 2,277 ms, over the bound**: the Off, the stack and the RAPI gap to be read again after 3.2b. Second readings, 2027-01-01, with 3.2b: Off 1,773 ms at worst from its arrival (2,116 ms from the press when the browser's first packet is lost), core 0 932 ms, RAPI gap 1,067 ms, main stack 24,080 B, lowest heap 56,232 B: all bounds met. Left as well: the 16 MB board, a badge reader
- [ ] 4.2 [L3] Owner, a unit with the badge reader: 50 handshakes while it polls. Check: it still reads a badge, without a power cut

## 5. End

- [ ] 5.1 Correct the study of 27 December and the roadmap M6. Archive with `README.md` in the same commit
