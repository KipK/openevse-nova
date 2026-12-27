## 0. Gate

- [x] 0.1 One review of the design by a fresh `architect`. Check: no open high or medium finding. Done 2026-12-27; five findings (A1 to A5) and the low ones are written into the design, the specs and these tasks.

## 1. Implementation

One agent per task, in this order; 1.5, 1.6 and 1.7 can run side by side once 1.4 is in.

- [x] 1.1 `rust-dev`, `evse-core/src/schedule.rs`: `random_start_min` in `Schedule` with its range in `is_valid`, `start`, `opens`, the state in force and `next_change` (D1, D3). Tests first, one per scenario of "A slot can start after a random delay" and of "The delay is fixed for a start". Properties on any schedule, zone and seed, those of the present tests: I1, I2, I3, and I4 against a walk minute by minute, clock changes included. With a window of 0, every present test passes unchanged. Check: `cargo test -p evse-core --test schedule --test schedule_table` [L1]
- [x] 1.2 `rust-dev`, same file: `mix` (D2), with one fixed value in a test so that it does not change by accident. Spread over 1000 **consecutive** identifiers, in steps of 1 and of 4, and over 1000 consecutive days for one identifier: every minute of a 30 min window is used and none takes more than twice its share. Check: `cargo test -p evse-core --test schedule` [L1]
- [x] 1.3 `rust-dev`, `evse-core/src/charger`: `schedule_seed` in `ChargerConfig`, `Slotted::follow` (D6), nothing else. One test per scenario of "The delay holds back only the slot", and the goal, a restart, an edit during a charge and the end of a Boost during the delay. A test counts the walks: none while the next change is ahead. Check: `cargo test -p evse-core` [L1]
- [x] 1.4 `rust-dev`, `config` and `api`: entry 2 of the user record with its line "if dropped", the exception in the rules of `schema.rs`, the range in `validate.rs`; the member in `ScheduleUpdate`, in the document and in `schedule_digest`; `api/openapi.yaml`: the member, and `in_slot` and `next_minute` during a delay. The present `PUT` bodies of the tests get the member. Check: `cargo test -p config -p api`, the reference record of version 0x80 still loads [L1]
- [ ] 1.5 `esp-firmware-dev`: the seed in `control::build`. Check: `firmware/esp32/build.sh release esp32` and `test esp32s3`, `NOVA_LINT=1` for both; image size and main stack recorded here, the stack at 32,768 B or more [L1]
- [ ] 1.6 `web-ui-dev`: the number field in Schedule, `emptySchedule`, the texts in both languages; "Clear the schedule" puts it back to 0. The Charge screen needs no change (D7): one test proves it. Check: `npm run check`, `npm test`, `npm run build`, `tools/ui-size.sh origin/main` recorded here. Above 126,976 B: stop and shorten, the limit is not raised in this change [L1]
- [ ] 1.7 `web-ui-dev`: `docs/en` and `docs/fr`, `scheduled-charging.md`: what the option does, that the real time is on the Charging screen, that a short slot gives less time to reach a goal. The sentence "Charging starts within a minute of that time" is corrected. Check: `npm test` passes with the help files, texts read by the owner [L1]
- [ ] 1.8 `rust-dev`, `tests/l2/test_schedule.py` (its `PUT` bodies have the member since 1.4, as those of `test_mqtt_state.py`, `test_mqtt_commands.py`, `test_mqtt_discovery.py`, `test_ota_rollback.py` and `test_api_routes.py`: run them too): a delayed start with a restart in the middle. All emulated units can have the same identifier, so the test tries starts until `next_minute` gives a delay of 3 min or more, restarts Nova during it, and reads the same `next_minute` after; `$FE` comes at that minute, not before. MQTT gives `schedule_in_slot` `OFF` meanwhile. Check: these files pass in the emulated chain [L2]

## 2. End

- [ ] 2.1 One code review by a read-only `senior-dev`, and `safety-reviewer` on 1.1 to 1.3 (they decide a permission gate). Check: no open finding
- [ ] 2.2 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]
