# Tasks

After `m6-ap-memory` and `m6-tls-client`. Same branch. Until 3.2 is done, `tls` on means no connection, never a clear one.

## 0. Probes and reviews

- [ ] 0.1 [L1] After `m6-tls-client` 1.8 (a trial on `main` can come first): `minimq` over an encrypted connection, `poll()` dropped at any wait, in a read, a write or a flush, the PINGREQ included (D5). Check: messages arriving during publishes, one byte at a time, for 10 minutes against Mosquitto; no lost session; the keepalive still goes out
- [ ] 0.2 [L1] Largest record sent by Mosquitto, EMQX and HiveMQ with 200 messages per second and a burst of retained messages, MQTT 5 and 3.1.1. Check: C9 filled in, buffers confirmed or changed
- [x] 0.3 [link] `release esp32` with the next version of `embedded-tls` and its correction of the empty record. Check: size written in D5. **Stop**: above 1,560,864 B, 3.2 does not start before the library is smaller, or the fallback of D5 is tried. Done 2027-01-01: 1,551,280 B with a stub of the `rsa` crate, 9,584 B under the stop
- [x] 0.4 Owner: decision on the free memory. Done 2026-12-31, written in the proposal
- [x] 0.5 Design review by a fresh `architect` and `safety-reviewer`. Done 2027-01-01: three and two high findings, all folded in

## 1. Storage

- [x] 1.1 [L1] `config`: the option, default, password rule, its line in `schema.rs`. Check: scenarios of `config` and `local-api`, earlier records unchanged, a full record. Done 2027-01-01
- [x] 1.2 [L1] `nvs-map`: sector 30, format, states, store and removal, one flash call per step. Check: both partition tables, a smaller and a malformed one; power cut at each flash word and in each erase; data of another firmware; damaged byte; sectors 0 to 29 and 31 untouched. Done 2027-01-01
- [x] 1.3 [L1] Job in the MQTT slot, steps after the settings, new revision also after a failure, factory reset. Check: store and removal at once; reset and Off between two steps; write error. Done 2027-01-01
- [x] 1.4 Firmware: the job in the `config` task as `history_step` does, back to the records after each flash call; the longer body; the key checked before the configuration is locked; the heap of an update's reserve; refusals of D3 (restart asked, read-only storage). Check: both images link; [L2] stored, replaced, removed, restart, factory reset, Off during a store
- [x] 1.5 Review of the group. Check: no open finding. Host part reviewed 2027-01-01 with group 2, code and safety: no high finding, corrected. Firmware part reviewed the same day, code and safety: one medium (heap left for an Off during the store), corrected with the low ones, L2

## 2. API

- [x] 2.1 [L1] `tls` and `certificate_set` in the resource, certificate route and its body, session rule, three errors, `openapi.yaml`. Check: scenarios of `local-api` and `api-auth`; client gone in the middle of the body. Done 2027-01-01
- [x] 2.2 [L1] `tls-client`: whether a certificate has a key that Nova can use; `Trust` from a stored certificate. Check: scenarios of "Trust comes from…", including an exact match without the key and a version 1 certificate. Done 2027-01-01
- [x] 2.3 [L1] Waits of D6 in `api::mqtt::reconnect`. Check: each line of the table; the clock set during a wait; readings refused after a change of certificate. Done 2027-01-01

## 3. Firmware

- [x] 3.1 One connection type for the session, on the clear connection first; no attempt once a restart is requested, and one under way ends then (D6); 2,000 ms for an update to get the memory. Check: L2 MQTT and update tests unchanged; size recorded
- [ ] 3.2 The encrypted case, after 1.8 and 0.3: `tls::Memory` in the admission with the reserve of D7, certificate read from the flash by the `config` task and given to the MQTT task after the revision, handshake, wipe, errors, nothing before the image is confirmed. Check: size against 1,572,864 B, stack added up again, `HELD_BYTES` exact
- [ ] 3.3 Code review by a read-only `senior-dev` and safety review of the group. Check: no open finding

## 4. Emulator

- [ ] 4.1 [L2] Mosquitto with TLS: private authority, self-signed, wrong name, expired, nothing stored, clear port, late clock, no clock then the right certificate. Certificate replaced, then removed, with a session open and during a handshake. Check: scenarios of `mqtt`; a capture shows neither user nor password in clear
- [ ] 4.2 [L2] Flood, return after a failed update, heap with two streams and over 50 refused connections. Handshake cut, then broker back: time to connect noted. Broker that makes Nova reset, or tries to: new image kept. Check: bounds of the specs
- [ ] 4.3 [L2] On one core, during an MQTT handshake with P-384: Off, overrun signal by HTTP, update asked, restart asked. Check: 2,000 ms for the Off, the signal acts in its usual time plus 1,200 ms at most, the update is admitted

## 5. Page and guides

- [x] 5.1 [L1] From the prototype on the branch `m6-ui-proto` (`19d40c68`), made smaller: no fingerprint, no warning of its own, no reading of DER lengths. Switch, port, certificate file, errors, in English and French. Check: `npm run check`, `npm test`, Chromium at 320 px, `tools/ui-size.sh origin/main`, and room left for the help of 5.2 Note 2027-01-01: written (switch, port, password asked, certificate file, errors; the other nine languages lack 13 texts). +941 B gzip against the page of `m6-language-packs`, 10,548 B left; Chromium at 320 px in French passes. The help of 5.2 costs the image nothing. Note 2027-01-02: two reviews closed and `origin/main` (676bea61) merged; the nine other languages completed; 124,312 B in all, 10,344 B left.
- [x] 5.2 Help and guides in both languages: where to find the certificate, the authority rather than the broker's own, P-256, P-384 or RSA, the name of the broker, short chains, what an open MQTT page allows. Check: help tests; the commands of the guide make a certificate that Nova accepts Note 2027-01-01: help and guides written in English and French. The two openssl commands of `home-meter.md` were run (OpenSSL 3.5) and their authority, and their broker certificate as an exact match, accepted by `tls-client` against `openssl s_server`, by address and by name (throwaway test). The Mosquitto add-on steps come from its documentation, not tried.
- [ ] 5.3 `api/mqtt.md` and `firmware/esp32/README.md`. Check: read again Note 2027-01-01: `api/mqtt.md` written ("Connection"); `firmware/esp32/README.md` not done here.
- [ ] 5.4 `tools/check.sh` on the merged tree. Check: every job passes

## 6. Hardware, owner

- [ ] 6.1 [L3] Dev board on a TLS broker for 24 h, with load shedding readings. Check: no session lost without a cause, free heap at least 73,728 B, main stack at most 24,576 B, result noted here
- [ ] 6.2 [L3] Test charger on the owner's Home Assistant, if its broker offers TLS; nothing is changed there without their agreement. Check: result noted here

## 7. End

- [ ] 7.1 Archive with `README.md` in the same commit
