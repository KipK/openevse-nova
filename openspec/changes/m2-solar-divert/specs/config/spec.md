# Spec Delta

## ADDED Requirements

### Requirement: Solar settings are stored in the installer record
The solar settings SHALL be stored in the installer record: the option (off by default), reference (grid surplus), accepted grid power (0 W), hold time (300 s) and home battery (none). A record stored before these settings SHALL read as the defaults, with no warning. While every solar setting is at its default, the stored record SHALL stay readable by the previous image.

#### Scenario: Record from before solar
- **WHEN** a unit starts with an installer record that has no solar settings
- **THEN** the option is off, the installer limits and the shedding settings apply as stored, and no warning is exposed

#### Scenario: Unit that never used solar
- **WHEN** the option was never turned on and the installer stores new shedding settings
- **THEN** the record has the version that the previous image reads

#### Scenario: Unreadable installer record
- **WHEN** the installer record is unreadable at start and the stored mode is Solar
- **THEN** no charge starts, and mode Solar reports "option off"

### Requirement: Solar settings are validated
Nova SHALL refuse solar settings that break any of these rules, naming the field and storing nothing:
- the reference is `grid` or `solar_power`;
- accepted grid power is 0–5000 W;
- the hold time is 0–3600 s;
- the battery setting is `none`, `battery_first` or `car_first`;
- the refresh delay is 5–600 s.

#### Scenario: Hold time too long
- **WHEN** the installer submits a hold time of 4000 s
- **THEN** the settings are refused naming the hold time, and nothing is stored

### Requirement: Solar settings keep the rest of the installer record
A change of the solar settings SHALL keep the installer maximum, the phase count and every shedding setting but the shared refresh delay, and a change of those SHALL keep the solar settings. It SHALL be refused as limits not set while no installer maximum or no chosen phase count is stored. It SHALL take effect only once stored, within 1000 ms, without a restart.

#### Scenario: Solar stored beside shedding
- **WHEN** load shedding is stored with a 9000 W limit and the installer stores solar settings
- **THEN** load shedding keeps its 9000 W limit, its fallback and its rise filter

#### Scenario: Write failed
- **WHEN** the write of new solar settings fails
- **THEN** the running and stored settings are unchanged and the failure is reported

### Requirement: The solar topics extend the MQTT record only when used
The topics of battery power and solar power for the car SHALL be stored with the other measurement topics in the MQTT record. While neither is set, the record SHALL stay readable by the previous image. A record stored before these topics SHALL read with both unset and no warning.

#### Scenario: Unit without solar topics
- **WHEN** neither topic is set and the installer stores another grid power topic
- **THEN** the record has the version that the previous image reads

#### Scenario: Battery power topic stored
- **WHEN** the installer stores a battery power topic and Nova restarts
- **THEN** every topic is under its own measurement, and the broker settings are unchanged

#### Scenario: Topic cleared before going back
- **WHEN** both topics are cleared, then the previous image is installed
- **THEN** that image reads the connection settings and its six topics

### Requirement: MQTT texts that do not fit together are refused as such
When every MQTT setting is valid but the whole record would be longer than its limit, the store SHALL be refused with an error of its own that gives the number of bytes to remove, for either part, before anything is stored.

#### Scenario: Everything at its longest
- **WHEN** all connection texts are at their longest and eight topics of 52 bytes are submitted
- **THEN** the store is refused as too long by 96 bytes, and the settings in force are unchanged

#### Scenario: Usual lengths
- **WHEN** host, client id, user, password and base topic take 119 bytes together
- **THEN** eight topics of 52 bytes are stored

## MODIFIED Requirements

### Requirement: Settings survive a restart
Nova SHALL store user settings, installer settings, system settings and credentials as separate records and restore them at start. User settings SHALL be stored whenever they differ in value from the last stored settings, latest value first: a change to Off within 1000 ms (except as in "Storage latency when heap is low"), a change from Normal to Solar within 1000 ms, any other change to Normal or Solar within 1000 ms but at most once per 10000 ms, a limit-only change within 30000 ms.

#### Scenario: Limit restored after restart
- **WHEN** the user sets a permanent limit of 10000 mA, 30000 ms pass, and Nova restarts
- **THEN** the charger starts with a permanent limit of 10000 mA

#### Scenario: Mode stored promptly
- **WHEN** the user sets mode Off, even right after other mode changes, with at least its 24 hot read cache lines available to storage, and Nova loses power 1500 ms later
- **THEN** Nova restarts in mode Off

#### Scenario: Automation tracking a limit
- **WHEN** the permanent limit changes every 1000 ms for 600000 ms
- **THEN** at most 21 user record writes happen and the last holds the latest value

#### Scenario: Mode toggling flood
- **WHEN** the mode alternates between Off and Normal every 100 ms for 60000 ms, then stays Off
- **THEN** at most 15 user record writes happen, and the stored mode is Off 1000 ms after the last change

#### Scenario: Change survives a dropped event
- **WHEN** the event queue overflows after the user selects mode Off
- **THEN** mode Off is still stored, because storage compares values

#### Scenario: Solar right after Normal
- **WHEN** the user sets mode Normal, then mode Solar 3 s later, and Nova restarts 1500 ms after that
- **THEN** Nova starts in mode Solar and does not charge from the grid in mode Normal

#### Scenario: Mode Solar restored
- **WHEN** the user sets mode Solar and Nova restarts 1500 ms later
- **THEN** Nova starts in mode Solar

### Requirement: Storage latency when heap is low
While a store in flight compacts the storage with fewer than its 24 hot read cache lines because free heap is low, a change to Off, Normal or Solar SHALL be stored within 5000 ms of the change (for Normal and Solar, or at the end of the Normal floor, whichever is later), counted from the change and including any user store already in flight, a provisional bound until measured on the target (owner decision 2026-12-12). The failed-write retry and the other bounds keep their values.

#### Scenario: Off stored late when heap is low
- **WHEN** the user sets mode Off while a store that compacts the storage runs with fewer than 24 read cache lines, a store of mode Normal included
- **THEN** mode Off is stored within 5000 ms of the change

### Requirement: An update or a rollback keeps the MQTT settings
The separation of the two parts SHALL NOT change the stored MQTT record. A record stored by an earlier image SHALL read with every topic under its own measurement, and a record without a topic of battery power or solar power for the car SHALL be readable by the image before these topics existed.

#### Scenario: Update with topics stored
- **WHEN** a unit with an MQTT record of version 1, 2 or 3 is updated
- **THEN** every topic of that record is under its own measurement, load shedding keeps its inputs, no record is written by the update, and no warning is exposed

#### Scenario: Return to the previous image
- **WHEN** the installer stores new topics, none for battery power or solar power for the car, then installs the image that preceded these two topics
- **THEN** that image reads the connection settings and every topic as stored
