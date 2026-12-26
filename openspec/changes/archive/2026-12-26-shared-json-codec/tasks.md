Base: `main` at the start of the change. Reference: `release esp32` rebuilt at that base (1,306,544 B at `1edda6db`). Starting point: branch `probe/http-json-size`, commits `ecd757c9`, `51c5081f`, `8b358bf8`.

## 0. Gates

- [x] 0.1 Design review by a fresh `architect`. Check: no open high or medium finding
      Done 2026-12-26: go with fixes, all applied to the design and the tasks.
- [x] 0.2 Safety review of the design. Check: no open finding on the mode, limit and installer bodies
      Done 2026-12-26: go with fixes, all applied. No path found to a higher current, a lost Off or limit, or a weaker authorization; 500,000 random edits of the probe's reader gave no difference beyond the two texts of D3.

## 1. Host crates

- [x] 1.1 `heapless` 0.9.4 in `rapi`, `evse-core`, `config`, `api` (D6). Check: the record tests pass unchanged; bytes of every record kind written before the change decode to the same values, and the same values give the same bytes [L1]
      Done 2026-12-26: `release esp32` 1,306,544 to 1,302,864 B. The golden records of the eight kinds, written before the change, are unchanged and pass both ways (`golden_records_decode_to_their_values`, `golden_records_are_the_current_encoding`; the entry of a vehicle limit in `vehicle.rs`). Two copies of strings between versions of `heapless` in the firmware (`mdns.rs`, `controller_info.rs`) are now clones.
- [x] 1.2 The shared reader and the bodies as tables (D1 to D4). Check: both comparisons of D7 on every body type, `solar_power_topic`, `soc_pct`, `range_km` and `range_mi` included, one long run recorded here; strings compared by content (reading `~` as `7` fails a test); a field table with `default` in place of required fails, tried on `power_limit_w`, `goal_wh`, `max_current_ma` and `accepted_grid_power_w`; a `SecretText` whose reading fails is wiped; installer bodies are still read only after the authorization witness; each scenario of the spec delta; arbitrary bytes never panic; mutations of "required", "repeated", "unknown" and "nothing after the value" each fail a test [L1]
      Done 2026-12-26: 23 body types, compared with the former serde types read by `serde-json-core`: each full body, every single change of a member, edited and arbitrary bytes. Default size on every run; one long run of 20,000,000 cases (87 s) passed. All the mutations named here fail a test, also: leading comma, `null` for an optional field, `solar_power_topic` with `default`, `SecretText` left filled. After the reviews (tests only): each rule of the text has a fixed case, because nine mutations of the reader survived the random tests; the order "witness, then body" is checked by `non_user_bodies_are_not_parsed_before_access_control` on every route of `ROUTES` whose access is not `User` (the firmware upload apart), where it listed nine paths; a password whose reading fails is shown to be emptied, its overwrite is checked by reading only.
- [x] 1.3 The shared writer (D5). Check: every document of the API and the WebSocket frames are byte-identical with both writers, and fail at the same buffer lengths [L1]
      Done 2026-12-26: 25 document types, WebSocket frames included, at every buffer length; every document that a unit test writes is compared too. The 448 sample bodies of the test suite are byte-identical before and after. One run of 200,000 cases of any text and number passed.
- [x] 1.4 `serde-json-core` as a test dependency only. Check: absent from `firmware/esp32/Cargo.lock` [L1]
      Done 2026-12-26: 0 mentions in `firmware/esp32/Cargo.lock`.

## 2. Firmware

- [x] 2.1 Build `release esp32` and `test esp32s3`, clippy on both; record image size, static RAM and the size of the HTTP tasks. Check: 45,000 B or more less than the reference; otherwise stop and tell the owner [L1]
      Done 2026-12-26: `release esp32` 1,306,544 B at the base, 1,255,872 B now: 50,672 B less. Static RAM: `.data` 8 B less, the other sections unchanged. HTTP tasks unchanged (27,328 and 11,712 B). `test esp32s3` 1,319,808 B. Clippy clean on both. Without `#[inline(never)]` on five small functions the gain is 44,672 B only.

## 3. Reviews and checks

- [x] 3.1 One code review and the `safety-reviewer` on the diff. Check: no open finding
      Done 2026-12-26: no defect in the code; the gaps found in the tests are closed (`311f7835`). The code review compared the reader with the shipped types and `serde-json-core` 0.6.0 on 20,000,000 cases: no difference beyond D3. The safety review compared 400,000 changed records per kind between `heapless` 0.8.0 and 0.9.4: same values, same bytes.
- [x] 3.2 `tools/check.sh` on the final tree, and `main_used` of `/debug/stats` after the same requests on the images before and after. Check: every job passes; at most 256 B more stack. Also the L2 files of the API, which the smoke of `tools/check.sh` leaves out [L1, L2]
      Done 2026-12-26 on the tree merged with `main`: every job passed (1,064 s); `release esp32` 1,256,480 B. `main_used` after the same 35 requests, one image at `main` and one with this change (`test esp32s3`): 22,548 B before, 21,620 B now, and never more than 32 B above at any step. L2: `test_commands`, `test_installer`, `test_auth`, `test_schedule`, `test_ap_password`, `test_wifi_join_station`, `test_console`, `test_web_ui_api`, `test_events`, `test_energy_meter`, `test_http`: 63 of 64 passed. The other one, `test_scenario_cancelled_requests`, failed the same way on `main`: it still counted four command slots, five since `bc9af473`; corrected here, it passes three times out of three.

## 4. Hardware (owner)

- [x] 4.1 On the test charger, from the page: change the mode, a limit, the schedule and one installer setting, then reload the page. Check: each is accepted and still there after a restart [L3]
      Done 2026-12-26 on the test charger, image of `1bbdb7e6`: passed, reported by the owner.
- [x] 4.2 The settings of the unit survive the update to this image. Check: network, MQTT, schedule, limits and the installer maximum are the same as before, and a mode Off set before the update is still Off after it [L3]
      Done 2026-12-26 on the test charger, image of `1bbdb7e6`: passed, reported by the owner.
