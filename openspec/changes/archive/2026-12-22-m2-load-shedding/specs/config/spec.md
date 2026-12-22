# Spec Delta

## MODIFIED Requirements

### Requirement: MQTT topics are validated
Nova SHALL refuse MQTT settings whose topics break any of these rules, naming the field and storing nothing:
- the base topic is 1–32 bytes;
- each measurement topic, the dynamic power limit included, is at most 52 bytes, and empty means not subscribed;
- every topic is UTF-8 without NUL, `+` or `#`, does not start with `$`, and has no leading or trailing `/`;
- measurement topics are distinct and are not under the base topic.

#### Scenario: Wildcard topic
- **WHEN** the installer submits `zigbee2mqtt/+/rms_current` as the L1 topic
- **THEN** the settings are refused naming the L1 topic, and nothing is stored

#### Scenario: Same topic twice
- **WHEN** the L1 and L2 topics are the same
- **THEN** the settings are refused naming the L2 topic

#### Scenario: Six topics of the maximum length
- **WHEN** the installer submits six valid measurement topics of 52 bytes each, with every other MQTT field at its longest
- **THEN** the settings are stored and read back unchanged after a restart

## ADDED Requirements

### Requirement: The MQTT record carries the dynamic power limit topic
The MQTT record SHALL also hold the topic of the dynamic power limit, empty when not set. A record stored before this topic existed SHALL read with no dynamic power limit topic and no warning.

#### Scenario: Record stored before the dynamic power limit topic
- **WHEN** a unit starts with an MQTT record of version 2, which has no dynamic power limit topic
- **THEN** its settings apply with no dynamic power limit topic, and no warning is exposed

#### Scenario: Topic stored
- **WHEN** the installer stores `home/meter/power_limit` as the dynamic power limit topic
- **THEN** after a restart the MQTT settings hold that topic and Nova subscribes to it

### Requirement: Shedding settings are stored in the installer record
The shedding settings SHALL be stored in the installer record, never in the MQTT record: enabled, power limit, current limit per phase, refresh delay, fallback and rise filter. An absent installer record, or one stored before these settings existed, SHALL read as shedding disabled, with no warning.

#### Scenario: Installer record from before shedding
- **WHEN** a unit starts with an installer record that has no shedding settings
- **THEN** shedding is disabled, the installer maximum and phase count apply as stored, and no warning is exposed

#### Scenario: MQTT record unreadable
- **WHEN** shedding is enabled with a power limit and the MQTT record is unreadable at start
- **THEN** the shedding settings still apply and the shedding fallback applies with the reason that there is no meter data source

### Requirement: An unreadable installer record never drops shedding silently
An unreadable installer record SHALL keep the installer maximum at 0 mA, as today, and SHALL read as shedding enabled with no limit set and the fallback `stop`, reported as `settings_unreadable`. Storing the installer limits again SHALL keep that state, across restarts, until the installer stores shedding settings; before the image mark, storing them over an unreadable record SHALL be refused as image not confirmed.

#### Scenario: Damaged installer record
- **WHEN** the installer record fails its integrity check at start
- **THEN** the gate "installer configuration invalid" is closed and the shedding state reports `settings_unreadable`

#### Scenario: Limits stored again after the damage
- **WHEN** the installer record was unreadable, the installer stores a new installer maximum and phase count, and Nova restarts
- **THEN** charging stays paused by load shedding with the reason `settings_unreadable`, until the installer stores shedding settings, enabled or not

### Requirement: Shedding settings are validated
Nova SHALL refuse shedding settings that break any of these rules, naming the field and storing nothing:
- the power limit is absent or 1,000–500,000 W;
- the current limit per phase is absent or 6,000–1,000,000 mA;
- enabled requires a power limit or a current limit;
- the refresh delay is 5–600 s;
- the fallback is `stop` or `min`;
- the rise filter is 0–900 s.

#### Scenario: Enabled without a limit
- **WHEN** the installer enables shedding with no power limit and no current limit
- **THEN** the settings are refused naming the power limit, and nothing is stored

#### Scenario: Refresh delay too short
- **WHEN** the installer submits a refresh delay of 2 s
- **THEN** the settings are refused naming the refresh delay

### Requirement: Shedding settings apply without a restart once stored
A change of shedding settings SHALL take effect only after its record was written successfully, within 1000 ms of the write, without a restart. A failed write SHALL leave running and stored settings unchanged and SHALL be reported. Before the running image is marked valid, a change SHALL be refused and never queued.

#### Scenario: Power limit lowered during a charge
- **WHEN** the installer stores a lower power limit that gives a cap of 10000 mA during a charge at 16 A
- **THEN** the permitted current is 10000 mA within 1000 ms of the write

#### Scenario: Store fails
- **WHEN** the record write of new shedding settings fails
- **THEN** the previous shedding settings keep running and a storage error is reported

#### Scenario: Before the image mark
- **WHEN** shedding settings are submitted before the running image is marked valid
- **THEN** they are refused as image not confirmed, and nothing is stored or queued

### Requirement: Installer limits and shedding settings do not overwrite each other
A change of the installer limits SHALL keep the shedding settings, and a change of the shedding settings SHALL keep the accepted installer maximum and phase count. A change of shedding settings SHALL be refused while no installer maximum is set, and while the phase count is marked defaulted, since a power limit needs the count the installer chose.

#### Scenario: Limits changed after shedding was set
- **WHEN** shedding is stored enabled with a 9000 W power limit and the installer then stores a new installer maximum
- **THEN** shedding is still enabled with a 9000 W power limit

#### Scenario: Shedding stored while a lower maximum is not saved yet
- **WHEN** the installer maximum went from 32000 to 16000 mA, its write failed so it runs unsaved, and new shedding settings are stored
- **THEN** after a restart the installer maximum is 16000 mA and the new shedding settings apply

#### Scenario: Lower maximum before the image mark
- **WHEN** a three-phase unit has an installer record stored before shedding existed, and the installer lowers the maximum before the running image is marked valid
- **THEN** the lower maximum is stored and applied, and the record stays readable by the previous image

#### Scenario: No installer maximum yet
- **WHEN** shedding settings are submitted on a unit with no installer maximum
- **THEN** they are refused as limits not set, and nothing is stored

#### Scenario: No chosen phase count yet
- **WHEN** shedding settings are submitted on a unit whose installer record predates the phase count
- **THEN** they are refused as limits not set and nothing is stored, and they are accepted once the installer has stored the limits with a phase count
