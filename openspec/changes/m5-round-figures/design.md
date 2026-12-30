# Design

## Facts

| Fact | Evidence |
|---|---|
| The controller takes whole amperes | `rapi_proc.cpp`, `case 'C'`: `u2.u8 = dtoi32(tokens[1])` |
| Nova already rounds the target down | `constraints.rs`, `permitted_ma / 1000`; spec `charge-constraints`, "Controller target conversion" |
| `$GC` field 4 is lowered to the cable in states B and C only; asleep it is the whole maximum | `GetMaxCurrentCapacity`; RAPI has no command for the rating |
| Switched off (0xFF) the controller no longer reads the pilot, so its vehicle flag does not move | `J1772EvseController::Update` returns early |
| A resync reads `$GC` before `$GS`, so before the state is known again | `crates/rapi/src/link/replies.rs`, `Step::Gc` |
| Clients compare caps with 6000 mA only | `web-ui/src/lib/shedding.ts`, `health.ts`; rounding down keeps `< 6000` true or false |

## Decisions

- **D1. Round where the state is written, not in the resolver.** Load shedding, its rise filter and the tie order keep the exact mA. `whole_amps` in `crates/api/src/state.rs` serves the state, the event and, through the state, MQTT.
- **D2. Round every cap, not only the permitted current.** The minimum of the caps still equals `permitted_ma`, so no client has to know the rule.
- **D3. The chosen limits stay exact** (`user_limit_ma`, `permanent_ma`, `installer_max_ma`): they are settings, given back as they were set.
- **D5. A lower bound beside the caps, not a cap.** `$GC` field 4 is the lower of the controller maximum and the cable rating while a vehicle is in state B or C (`GetMaxCurrentCapacity`), and RAPI has no command for the rating. A cap of 32 A for such a cable would tie with the controller maximum, win the tie and name the cable as the limit. Kept while the controller sleeps with the vehicle connected; the table below says when it is forgotten. The widest state document grows to 3,434 B and `STATE_BUF` to 3,436 B, so the heap reserve of an update grows by 56 B (two reply buffers), to 45,208 B held and 57,496 B full; `test_scenario_held_upload_beside_event_streams` checks that an upload still fits beside the event streams.
- **D4. One decimal for the whole page**, in `formatNumber`. The current is in the block of the power because both come from the same reading and age together.

## Failure modes of D5

| Failure | Without a rule | Rule |
|---|---|---|
| The `$AT` of a pause is lost, `$GC` is read asleep | "32 A" for a 20 A cable during the pause | Forgotten when a `$GS` shows that B or C has ended |
| The link is lost, the cable may change | The old value stays | Forgotten with the link; "—" until the car is in B or C again |
| Switched off (vehicle wake), the cable may change | The flag still says connected | Forgotten in every state but B, C and asleep with the flag |
| Nova starts with a 20 A cable plugged in | `controller_max` reads 20 A (known, label only) | "20 A or more": true |
| The controller misreads its cable input during `$SC` (one sample) | The cap of the cable goes away in the controller itself | None in Nova: the controller then no longer limits either |
| The browser loses Nova | - | "OK" and the cable stay, greyed like the other values |
