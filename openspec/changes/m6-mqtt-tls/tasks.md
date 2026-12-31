# Tasks

After `m6-ap-memory` and `m6-tls-client`. Independent of `m6-github-update`, but the size limit of the page comes from it. Same branch.

## 0. Probes and reviews

- [ ] 0.1 [L1] After `m6-tls-client` 1.8: `minimq` over an encrypted connection, `poll()` dropped at any time (D5). Check: messages arriving during publishes, one byte at a time, for 10 minutes against Mosquitto; no lost session; the keepalive still goes out
- [ ] 0.2 [L1] Largest record sent by Mosquitto, EMQX and HiveMQ with 200 messages per second, MQTT 5 and 3.1.1. Check: C9 filled in, reception and TCP buffers confirmed or changed
- [ ] 0.3 [L1] The new entry of the MQTT record: longest record against 560 B, and the text shown when it does not fit. Check: written in the design
- [x] 0.4 Owner: decision on the free memory. Done 2026-12-31, written in the proposal
- [ ] 0.5 Design review by a fresh `architect` and `safety-reviewer`. Check: no open high finding

## 1. Storage

- [ ] 1.1 [L1] `config`: the option, default, validation, password rule. Check: scenarios of `config` and `local-api`, earlier records
- [ ] 1.2 [L1] `nvs-map`: the two sectors, format, read at start, store, removal, one flash call per step. Check: both partition tables, power cut at each flash word and erase, history untouched, damaged sectors
- [ ] 1.3 Firmware: steps in the `config` task after the settings, factory reset, warning. Check: both images link
- [ ] 1.4 Review of the group. Check: no open finding

## 2. API

- [ ] 2.1 [L1] `tls` and `certificate_sha256` in the resource, certificate route, session rule, three errors, `openapi.yaml`. Check: scenarios of `local-api`
- [ ] 2.2 [L1] Trust rule in `tls-verify`: stored alone, exact match, known authorities. Check: scenarios of "Trust comes from…", including an exact match without the key

## 3. Firmware

- [ ] 3.1 One connection type for the session, on the clear connection first. Check: L2 MQTT tests unchanged; size recorded
- [ ] 3.2 The encrypted case: `tls::Memory` in the admission, handshake, orderly end, wipe, errors of `m6-tls-client` D7, waits after an error. Check: size against 1,572,864 B, stack, `HELD_BYTES` exact
- [ ] 3.3 Code review by a read-only `senior-dev` and safety review of the group. Check: no open finding

## 4. Emulator

- [ ] 4.1 [L2] Mosquitto with TLS: private authority, self-signed, wrong name, expired, nothing stored, clear port, late clock, certificate replaced while connected. Check: scenarios of `mqtt`; a capture shows neither user nor password in clear
- [ ] 4.2 [L2] Flood, Off, RAPI gap, update beside 2 streams, return after a failed update, heap over 50 refused connections. Check: bounds of the specs

## 5. Page and guides

- [ ] 5.1 [L1] From the prototype on the branch `m6-ui-proto` (`19d40c68`): switch, port, certificate file, errors, in English and French. Check: `npm run check`, `npm test`, Chromium at 320 px, `tools/ui-size.sh origin/main`
- [ ] 5.2 Help and guides in both languages: where to find the certificate, give the authority rather than the broker's own, P-256, P-384 or RSA. Check: help tests; the commands of the guide make a certificate that Nova accepts
- [ ] 5.3 `api/mqtt.md` and `firmware/esp32/README.md`. Check: read again
- [ ] 5.4 `tools/check.sh` on the merged tree. Check: every job passes

## 6. Hardware, owner

- [ ] 6.1 [L3] Dev board on a TLS broker for 24 h, with load shedding readings. Check: no session lost without a cause, free heap at least 73,728 B, result noted here
- [ ] 6.2 [L3] Test charger on the owner's Home Assistant, if its broker offers TLS; nothing is changed there without their agreement. Check: result noted here

## 7. End

- [ ] 7.1 Archive with `README.md` in the same commit
