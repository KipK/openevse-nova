# Spec Delta

## MODIFIED Requirements

### Requirement: Factory reset erases in a safe order
A factory reset SHALL store mode Off, then erase the energy meter, installer, user, system, MQTT, vehicle, access-point password and credentials records in that order, retrying a failed step until it succeeds, then restart Nova. An interrupted reset SHALL never leave a unit commissioned and unclaimed, nor charge once mode Off is stored. User commands SHALL be refused while it runs, and a step that keeps failing SHALL be reported.

#### Scenario: Reset interrupted after mode Off is stored
- **WHEN** power is lost after the Off user record is stored and before the installer record is erased
- **THEN** after restart the unit is commissioned and claimed, in mode Off, and no charge is requested

#### Scenario: Reset step keeps failing
- **WHEN** a step of a factory reset fails 3 times in a row
- **THEN** the warning "reset stalled" is exposed, the step is retried every 1000 ms, and no later step runs before it succeeds

#### Scenario: Reset interrupted after the installer record
- **WHEN** power is lost after the installer record is erased and before the credentials record is erased
- **THEN** after restart the gate is closed, the PIN is still required, and no claim is possible

#### Scenario: Reset completed
- **WHEN** a factory reset completes
- **THEN** no record exists, the unit is unclaimed, the energy meter reads 0 Wh, MQTT is disabled, no vehicle topic is set, and no charge is requested until commissioning

#### Scenario: Meter erased by the reset
- **WHEN** a factory reset completes on a unit whose meter held 1235000 Wh
- **THEN** after the restart the total energy is 0 Wh and the warning `energy_meter_unreadable` is not exposed

#### Scenario: MQTT password erased by the reset
- **WHEN** a factory reset completes on a unit with an MQTT password stored
- **THEN** after the restart `password_set` is false and no MQTT connection is attempted

## ADDED Requirements

### Requirement: The vehicle topics have their own record
The four vehicle topics and the unit of the range SHALL be stored in a record of their own. An absent or unreadable record SHALL read as no vehicle topic, in km, and SHALL change no other setting. A store SHALL be kept across restarts and updates.

#### Scenario: Longest topics
- **WHEN** four vehicle topics of 52 bytes are stored and Nova restarts
- **THEN** they are read back unchanged

#### Scenario: Unreadable record
- **WHEN** Nova starts with an unreadable vehicle record
- **THEN** no vehicle topic is set, and MQTT, the limits and the charge work as before

#### Scenario: Power cut
- **WHEN** power is lost during a store of the vehicle topics
- **THEN** after the restart the old or the new topics are read, never a mix

### Requirement: No vehicle item is written before the image mark
Until the running image is marked valid, Nova SHALL refuse to store vehicle topics and SHALL write no item of the vehicle kind, by a store of another record or by a factory reset included, so that the image it may roll back to never finds an item it does not know.

#### Scenario: Rollback
- **WHEN** a new image stores mode Off before it is marked, then rolls back to an image that does not know the vehicle record
- **THEN** the map holds no vehicle item, and the previous image reads every record it knows

#### Scenario: Topics too early
- **WHEN** vehicle topics are submitted before the mark
- **THEN** they are refused as `image_not_confirmed` and nothing is written

### Requirement: Vehicle topics follow the topic rules
Each vehicle topic SHALL be empty or follow the rules of a measurement topic. Measurement and vehicle topics SHALL all be distinct, and none SHALL be under the base topic, whichever record is stored last. A store that breaks a rule SHALL be refused, naming the field.

#### Scenario: Topic already used by a measurement
- **WHEN** the state of charge topic submitted is the stored solar power topic
- **THEN** the store is refused naming the state of charge topic, and nothing is stored

#### Scenario: Measurement on a vehicle topic
- **WHEN** a measurement topic submitted is the stored range topic
- **THEN** the store is refused naming the measurement, and nothing is stored

#### Scenario: Nova's own topic
- **WHEN** the base topic is `nova/a` and the state of charge topic submitted is `nova/a/vehicle_soc_pct`, or that topic is stored and the base topic submitted is `nova/a`
- **THEN** the store is refused

#### Scenario: Two stores at once
- **WHEN** a store of the vehicle topics is submitted while a store of the MQTT record waits or runs, or the reverse
- **THEN** the second is refused as busy

### Requirement: A vehicle limit is stored with the user settings
A session limit by state of charge or range SHALL be stored in the user record with its kind, its unit, its target, whether it was reached and whether it was set with a vehicle connected, under the same delays and write limits as a limit in time or energy. An invalid one SHALL follow the rule of an unreadable user record.

#### Scenario: Restart with the limit reached
- **WHEN** a limit of 80 % was reached 60 s ago and Nova restarts with the car connected
- **THEN** the charge stays paused with the gate "session limit reached"

#### Scenario: Whole life of a limit
- **WHEN** a limit of 80 % is set, 500 messages arrive, it is reached, and the car is unplugged
- **THEN** exactly 3 user record writes happen because of it

#### Scenario: Off with a limit
- **WHEN** a limit of 300 km is set and mode Off follows 100 ms later
- **THEN** the Off is stored as fast as without the limit
