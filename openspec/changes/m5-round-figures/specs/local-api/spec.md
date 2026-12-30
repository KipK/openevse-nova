## ADDED Requirements

### Requirement: Caps and the permitted current are whole amperes
Every member of `limits.caps` and `permitted_ma`, in the state, in the `limit` event and over MQTT, SHALL be rounded down to whole amperes, which is all that the controller takes.

#### Scenario: Cap between two amperes
- **WHEN** the load shedding cap is 19921 mA and every other cap is higher
- **THEN** `caps.load_shedding` and `permitted_ma` are 19000, and so is the current asked of the controller

### Requirement: The state says what a cable that limits nothing carries
While a vehicle is connected, the controller reads the cable and the cable lowers nothing, the state SHALL give in `limits.cable_at_least_ma` the controller maximum, which the cable then carries at least. It SHALL be forgotten whenever the cable may have changed unseen: the link lost, or the controller in any state but B, C or asleep with the vehicle connected. Otherwise the member SHALL be absent. It SHALL NOT be a cap: `limits.caps.cable` stays null and `binding` does not change.

#### Scenario: Cable that limits nothing
- **WHEN** a 32 A cable is plugged with a vehicle, the cable detection is on and the controller maximum is 32 A
- **THEN** `cable_at_least_ma` is 32000 and `caps.cable` is null

#### Scenario: Weaker cable
- **WHEN** a 20 A cable is plugged under the same maximum while Nova runs
- **THEN** `caps.cable` is 20000 and `cable_at_least_ma` is absent

#### Scenario: Charge paused
- **WHEN** the charge is paused with the vehicle connected, and then the vehicle is unplugged
- **THEN** `cable_at_least_ma` stays during the pause and is absent after the unplug

#### Scenario: Pause seen late
- **WHEN** a 20 A cable is plugged and the message of the pause, or the link, is lost
- **THEN** `cable_at_least_ma` is absent during the pause

#### Scenario: Cable not read
- **WHEN** the cable detection is off
- **THEN** `cable_at_least_ma` is absent

## MODIFIED Requirements

### Requirement: State lists every current cap
The state SHALL include `limits.caps` with one member per cap source (`comms_loss`, `cable`, `controller_max`, `installer`, `user`, `load_shedding`, `solar`), each the mA that entered the minimum, stale-safe values included, or null when not active. The minimum of the non-null members SHALL equal `permitted_ma`, except while `vehicle_wake` is `short`: `permitted_ma` is then the lower of it and 8000, and `binding` still names the lowest cap.

#### Scenario: Cable below the user limit
- **WHEN** the cable rating is 13000 mA, the user limit 16000 mA and the installer maximum 32000 mA, link up, shedding disabled, mode Normal
- **THEN** `caps` has cable 13000, user 16000, installer 32000, `comms_loss` null, `load_shedding` null, `solar` null, and `permitted_ma` is 13000

#### Scenario: Caps agree with the permitted current
- **WHEN** any combination of cap inputs is resolved, without a short charge at plug-in
- **THEN** the minimum of the non-null caps equals `permitted_ma`

#### Scenario: Load shedding binds
- **WHEN** the load shedding cap is 11000 mA and every other cap is higher
- **THEN** `caps.load_shedding` is 11000, `binding` is `load_shedding` and `permitted_ma` is 11000
