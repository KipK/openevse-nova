# Tasks

## 1. Code

- [x] 1.1 `publish.rs`, `discovery.rs`, `api/mqtt.md`: D1 to D4. Check: a test per scenario, the document compared with the tables, tests of `api` pass [L1]. Done 2026-12-29
- [x] 1.2 `build.sh release esp32` passes its gate, size noted here. Done 2026-12-29: 1,364,624 B (+144 B, headroom 58,240 B)
- [x] 1.3 One code review. Check: no high finding left. Done 2026-12-29: no high finding; `api/mqtt.md` gave necessary conditions as if they were enough, corrected

## 2. Emulator

- [x] 2.1 `tests/l2/test_mqtt_discovery.py`: a badge required, then free again: the entities and the topics come and go. Check: the file passes [L2]. Done 2026-12-29 on `test esp32s3`

## 3. Hardware

- [x] 3.1 Test charger and the owner's Home Assistant, a badge required and the start without a badge allowed: both entities appear, and the card shows **Start without badge** once a car is plugged in; one press starts the charge [L3]. Closed 2026-12-30: the owner decided to archive; no result with a car was recorded, so the button with a car plugged in is also in `v1-real-charger-validation` 2.25

## Workflow follow-up

- Archive with `README.md` in the same commit.
- The card uses both entities (`openevse-nova-card`).
