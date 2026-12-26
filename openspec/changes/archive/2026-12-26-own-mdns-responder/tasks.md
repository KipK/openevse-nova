# Tasks

## 1. Answers (`crates/api`)

- [x] 1.1 Bring `api::mdns` from the probe (design D1 to D4), with its host tests: name lookup, service discovery, service enumeration, simple resolver, response ignored, malformed and looping packets, reply buffer too short. Check: the tests pass, one proptest at default size included, and a mutation of the loop guard and of the "is a response" test each fail one [L1]
      Done: 14 tests pass, 2 of them proptests; without the loop guard `scenario_malformed_packet` fails (and the proptests hang), without the response test `scenario_response_from_another_unit` and one proptest fail.
- [x] 1.2 Add the replies of `edge-mdns` 0.9.0 as reference bytes (design D8): announcement, A lookup, service browse, simple resolver. Check: byte-identical for the first three, same records for the last [L1]
      Done: `sends_what_edge_mdns_sent`, bytes written by `edge-mdns` 0.9.0 in a scratch crate; announcement (175 B), lookup (45 B) and browse (138 B) identical, simple resolver the same records, 68 B against 51 B.
- [x] 1.3 Run the comparison with `edge-mdns` once on the final code, 20,000 random packets, in a scratch copy. Check: multicast replies byte-identical, replies to other ports with the same records and destination; result recorded here, nothing committed [L1]
      Done on 20,000 packets: port 5353, 7,457 identical and 6,635 silent in both; other ports, 2,806 silent in both, 3,102 same records and destination (1,419 of them but for letter case: `edge-mdns` reuses the asker's spelling of a name), at most 28 B longer with one question and 164 B with several; no packet answered by one side only.

## 2. Firmware

- [x] 2.1 Rewrite `firmware/esp32/src/mdns.rs` on embassy-net's UDP socket (design D5 to D7), remove `edge-mdns` from `Cargo.toml` (the `multicast` feature moves to `embassy-net`), and correct the comments that name it (`crates/api/Cargo.toml`, `ap_dhcp.rs`). Check: `release esp32` and `test esp32s3` build, clippy passes, `edge-mdns` is gone from `Cargo.lock` [L1]
      Done: `release esp32` and `test esp32s3` build, clippy passes on both (`NOVA_LINT=1`), no `edge-mdns` in `Cargo.lock`.
- [x] 2.2 Record here the size and the static RAM of `release esp32`, before and after. Check: gain of at least 20,000 B; otherwise stop and tell the owner [L1]
      Done: image 1,340,016 to 1,306,608 B (-33,408 B, headroom 116,256 B); static RAM (`.data` + `.data.wifi` + `.bss`) 162,604 to 160,716 B (-1,888 B). Free heap and stack high-water marks not measured.

## 3. Emulator

- [x] 3.1 Run `test_scenario_name_lookup` and `test_scenario_name_lookup_responder_starts_after_the_address` (`tests/l2/test_network.py`). Their only change: the line looked for as a failure, `mdns: stopped`, becomes the warnings of the new task. Check: both pass, and a new warning text not in the test would be seen by reading the log [L2]
      Done: 2 passed on `test esp32s3`, esp-emu 1.5.0 (42 s); `..._responder_starts_after_the_address` now refuses any warning of the task (the lookup test cannot: esp-emu is killed with its last lines still buffered), and the logs hold the announcement line only.
- [x] 3.2 Extend the name lookup test: a malformed packet then a valid query, and a query from another port than 5353 where esp-emu relays it. Check: the valid query is answered; what the emulator cannot relay is recorded here [L2]
      Done: a query from another port is answered to it with its identifier and question; three malformed packets get nothing and the next queries are answered. Not possible: "Asker gone". esp-emu sends the reply out even for an address that nobody has (forged `10.0.2.99`, and `10.0.2.200` in a temporary build), so a send never stalls; D6 was checked only on the PC with smoltcp 0.13.1 alone (the unsent packet holds the next one; after `close` and `bind` the announcement leaves 1 s later, hop limit still 255), the rest is 4.3.
- [x] 3.3 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]
      Done: soak, host, api, firmware and l2 pass (1,152 s). `release esp32` after the review fixes: 1,306,448 B, headroom 116,416 B.
- [x] 3.4 One code review by an agent that did not write the code. Check: no open finding
      Done: go, three low findings. Fixed: a refused reply is no longer logged (any device could fill the console), and the note of 3.1. No change: a device that keeps forging senders can starve simple resolvers while it lasts; askers on port 5353 still get the announcements.

## 4. Hardware (owner)

- [x] 4.1 On a dev board on the owner's network: open `http://<hostname>.local` from the Android phone, a Linux PC and a Windows PC, and see the service in a service browser. Check: each opens the page, and the service shows port 80 [L3]
      Pass, reported by the owner on 2026-12-26: test charger, `release esp32` at `56182ff3`.
- [x] 4.2 Give the board another address in the router and make it reconnect, with a packet capture on a PC. Check: the new address is announced within 5 s, no later mDNS packet of the board carries the old one, and the name leads to the board without restarting it [L3]
      Pass, reported by the owner on 2026-12-26: test charger, `release esp32` at `56182ff3`.
- [x] 4.3 From a PC, send a query from another port with a forged source address that nobody has on the network, then look the name up normally. Check: the normal lookup is answered within 5 s [L3]
      Pass, reported by the owner on 2026-12-26: test charger, `release esp32` at `56182ff3`.
- [x] 4.4 With the test charger on the same network, look up both names. Check: each name gives its own address, and both services are listed [L3]
      Pass, reported by the owner on 2026-12-26: test charger, `release esp32` at `56182ff3`.

## Workflow follow-up

- Add the Apple check (iPhone, Mac, Safari) to `v1-real-charger-validation` group 5.
- Archive with `README.md` updated in the same commit: image size, the libraries paragraph that names edge-mdns, roadmap line.
- Delete the branch `probe/mdns-responder-size` and its worktree.
- The next change (HTTP, JSON, `config_task`) takes the size of 2.2 as its reference.
