## MODIFIED Requirements

### Requirement: Records are self-validating
Every record SHALL carry its key, a schema version and an integrity check. A record whose check fails, whose version is unknown or newer, or whose values are outside their absolute valid range SHALL be unreadable, and a warning SHALL be exposed. A user limit above the installer maximum but within 6000 to 80000 mA SHALL stay readable.

#### Scenario: Corrupted byte
- **WHEN** one byte of a stored installer record is flipped
- **THEN** the record is unreadable and the warning "installer configuration unreadable" is exposed

#### Scenario: Record from a newer firmware
- **WHEN** an image that is not confirmed starts on a user record of a version above the highest one it knows, runs without a command, and restarts
- **THEN** the charger is in mode Off at 6000 mA with `user_settings_lost` exposed, and the record is still there, byte for byte

#### Scenario: Stored limit above the installer maximum
- **WHEN** the user record holds 40000 mA and the installer maximum is 32000 mA
- **THEN** the record is readable and the charger clamps the limit to 32000 mA

#### Scenario: Arbitrary stored bytes
- **WHEN** any byte sequence up to 1024 bytes, including envelopes with a valid integrity check, is loaded as any record
- **THEN** loading returns a configuration within every valid range, without panic

## ADDED Requirements

### Requirement: An unconfirmed image keeps a newer user record
An image that is not confirmed SHALL NOT replace by itself a user record of a newer version. From one of these on, the record SHALL be replaced as any unreadable one:
- a command sets the mode or a limit, even to the value in force;
- the schedule is set;
- the unit is commissioned;
- a factory reset erases it;
- the image is confirmed.

#### Scenario: Off over a record from a newer firmware
- **WHEN** the user presses Off on that image, which is already in mode Off
- **THEN** the Off is stored, and the newer image starts in mode Off

#### Scenario: Start of a car over a record from a newer firmware
- **WHEN** the option "manual start" is turned on with a car present on that image
- **THEN** the record is left as it is

#### Scenario: Confirmed image over a record from a newer firmware
- **WHEN** that image is confirmed
- **THEN** the record is replaced by the settings in force
