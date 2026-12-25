# Spec Delta

## ADDED Requirements

### Requirement: Optional fields evolve independently
Within a supported major format and record kind, Nova SHALL identify optional additions by stable IDs independent of field names and declaration order. It SHALL use the specified immutable default for an absent addition, ignore unknown optional values on read and validate known values. An ID SHALL never change meaning, units or encoding or be reused.

#### Scenario: Older reader sees a new option
- **WHEN** a newer writer saves an extra optional MQTT field beside the Discovery and command flags
- **THEN** the older reader of the same major loads all known settings without a warning and writes nothing on boot

#### Scenario: New reader sees an absent option
- **WHEN** the newer reader loads an earlier record without that field
- **THEN** the option has its declared default and every stored value keeps its meaning

#### Scenario: Malformed addition
- **WHEN** an otherwise intact record has a duplicate ID, invalid length, truncated value or invalid known field
- **THEN** the record follows its unreadable path even with a valid CRC and no partially decoded settings apply

### Requirement: Optional fields are safe to ignore
A setting whose omission could relax a limit, enable charging or grant access SHALL require an incompatible format unless the older interpretation is demonstrably safe. Optional additions SHALL never grant access after credential or broker changes. Every optional field SHALL remain valid across every permitted edit of the older reader. The per-kind capacity rules SHALL remain stable across readers of one major and cover known and unknown entries together.

#### Scenario: Unsupported restriction
- **WHEN** an earlier reader encounters an installer major containing a restriction it cannot enforce
- **THEN** the installer record is unreadable, the installer gate stays closed and a warning is exposed

#### Scenario: Malformed credential extension
- **WHEN** a credential record has a valid CRC and a truncated extension
- **THEN** installer access requires recovery and no PIN claim is possible

#### Scenario: Independent setting
- **WHEN** an older reader changes a known value beside a newer optional field
- **THEN** the newer reader accepts the edited record without resetting the option

### Requirement: Edits retain unknown optional fields
Every successful replacement of a readable record SHALL preserve unknown optional entries byte for byte, including through deferred and repeated edits. A deliberate erase SHALL discard them. Nova SHALL keep the 560-byte total limit, include retained bytes in fit checks and refuse oversized writes before changing flash. It SHALL reserve enough capacity for mandatory safety writes. Unknown data SHALL receive the same secret protection as credentials.

#### Scenario: Edit and return
- **WHEN** reader B writes an optional field, older reader A changes the broker port and then a measurement topic, and B boots again
- **THEN** B sees both edits, the original field bytes, the original password and both Home Assistant options

#### Scenario: MQTT reference sizes
- **WHEN** the MQTT size examples with 117 bytes of connection text or all texts at maximum are encoded with no extensions
- **THEN** the first fits with eight 52-byte topics and the second exceeds the limit by 98 bytes

#### Scenario: No space for an edit
- **WHEN** a valid MQTT edit including retained fields would occupy 563 bytes
- **THEN** the error reports 3 excess bytes, the active settings and flash stay unchanged and no retained field is discarded

#### Scenario: Off with extensions
- **WHEN** the largest permitted user extension set is present and the user selects Off
- **THEN** the immediate save fits, retains the extensions and restores Off after restart

#### Scenario: Reset
- **WHEN** a factory reset erases an extended record and a fresh record is created
- **THEN** no previous extension is restored

### Requirement: One firmware format per kind
Firmware SHALL read and write only the extensible baseline for each kind. It SHALL NOT decode historical payloads or migrate them. A map containing a pre-transition Nova record SHALL remain read-only, with charging blocked and installer access in recovery until storage is replaced. No boot or image confirmation alone SHALL rewrite configuration.

#### Scenario: Mixed map
- **WHEN** a map includes an old MQTT v5 envelope beside current records
- **THEN** no payload conversion, write, erase or credential claim occurs and charging stays inhibited

#### Scenario: Cleared schedule
- **WHEN** a user removes the last schedule and session limit
- **THEN** the next save uses the same major and retains optional fields

### Requirement: Device-specific offline restoration
The host handover SHALL verify a separate backup for each test device before changing either. It SHALL preserve record presence and values including credentials and energy. It SHALL reject incomplete, changed, unreadable or mismatched sources without modifying the device. Secrets SHALL stay out of logs and command arguments.

#### Scenario: Wrong device
- **WHEN** a backup from the test charger is selected for the test board
- **THEN** restoration is refused before any device write

#### Scenario: Full restoration
- **WHEN** the agent restores a verified backup into a new partition image
- **THEN** independent decoding yields the same logical records including the PIN verifier, limits, topics, Discovery flags and energy counters

## MODIFIED Requirements

### Requirement: The installer sets the phase count
The installer record SHALL hold the charger's phase count, 1 or 3, with the installer maximum. Commissioning SHALL require it. Once stored, it SHALL apply without a restart. It SHALL change no current limit: installer and user limits stay currents per phase.

#### Scenario: Commissioning stores the phase count
- **WHEN** the installer commissions a fresh unit with 32000 mA and a phase count of 3
- **THEN** the installer record holds 32000 mA and 3 phases, and the gate opens

#### Scenario: Switch to three-phase
- **WHEN** the installer stores a phase count of 3 during a charge at 16000 mA
- **THEN** the next power and energy figures use 3 phases and the charging current stays 16000 mA

#### Scenario: Record from before the phase count
- **WHEN** the host restores the golden version-1 installer record with 32000 mA and the device boots on the result
- **THEN** the installer maximum is 32000 mA and the phase count is 1

### Requirement: A phase count not chosen by the installer is marked defaulted
Nova SHALL mark the phase count as defaulted when the stored provenance flag is set or when the installer record is unreadable, until a PUT stores an explicit count in the current record. A defaulted or unknown phase count SHALL count as 3 for any future power limit; only an explicit count SHALL count as itself.

#### Scenario: Unreadable installer record
- **WHEN** the installer record fails its integrity check at start
- **THEN** the phase count reads 1 and is marked defaulted

#### Scenario: Single-phase stored before the image mark
- **WHEN** an explicit single-phase PUT is successfully stored before the image mark
- **THEN** the phase count is no longer marked defaulted, in the same boot and after a restart

### Requirement: MQTT settings are a record of their own
The MQTT settings SHALL be stored in their own record:
- enabled, broker host and port;
- the protocol, MQTT 5 or MQTT 3.1.1;
- client id and user;
- the password, as a secret;
- the base topic;
- the topics of grid power, of grid current on L1, L2 and L3, and of grid voltage;
- the retained-values option.

An absent record SHALL read as MQTT disabled, port 1883, protocol MQTT 5, client id `nova-<device id>` and base topic `nova/<device id>`, retained values off, with no warning.

#### Scenario: Fresh unit
- **WHEN** a unit starts without an MQTT record
- **THEN** MQTT is disabled and no warning is exposed

#### Scenario: Record stored before the retained option
- **WHEN** the host restores a v1 MQTT source and the unit starts with the restored record
- **THEN** its settings apply with retained values not used, and no warning is exposed

#### Scenario: Record from a newer firmware
- **WHEN** a unit starts with an MQTT record of a version above the one it knows
- **THEN** the record is unreadable: MQTT is disabled and `mqtt_config_unreadable` is exposed

### Requirement: The MQTT record carries the dynamic power limit topic
The MQTT record SHALL also hold the topic of the dynamic power limit, empty when not set.

#### Scenario: Record stored before the dynamic power limit topic
- **WHEN** the host restores a v2 MQTT source and the unit starts with the restored record
- **THEN** its settings apply with no dynamic power limit topic, and no warning is exposed

#### Scenario: Topic stored
- **WHEN** the installer stores `home/meter/power_limit` as the dynamic power limit topic
- **THEN** after a restart the MQTT settings hold that topic and Nova subscribes to it

### Requirement: Shedding settings are stored in the installer record
The shedding settings SHALL be stored in the installer record, never in the MQTT record: enabled, power limit, current limit per phase, refresh delay, fallback and rise filter. An absent installer record SHALL read as shedding disabled, with no warning.

#### Scenario: Installer record from before shedding
- **WHEN** the host restores an installer record from before shedding and the unit starts with the restored record
- **THEN** shedding is disabled, the installer maximum and phase count apply as stored, and no warning is exposed

#### Scenario: MQTT record unreadable
- **WHEN** shedding is enabled with a power limit and the MQTT record is unreadable at start
- **THEN** the shedding settings still apply and the shedding fallback applies with the reason that there is no meter data source

### Requirement: Installer limits and shedding settings do not overwrite each other
A change of the installer limits SHALL keep the shedding settings, and a change of the shedding settings SHALL keep the accepted installer maximum and phase count. A change of shedding settings SHALL be refused while no installer maximum is set, and while the phase count is marked defaulted, since a power limit needs the count the installer chose.

#### Scenario: Limits changed after shedding was set
- **WHEN** shedding is stored enabled with a 9000 W power limit and the installer then stores a new installer maximum
- **THEN** shedding is still enabled with a 9000 W power limit

#### Scenario: Shedding stored while a lower maximum is not saved yet
- **WHEN** the installer maximum went from 32000 to 16000 mA, its write failed so it runs unsaved, and new shedding settings are stored
- **THEN** after a restart the installer maximum is 16000 mA and the new shedding settings apply

#### Scenario: Lower maximum before the image mark
- **WHEN** a three-phase unit has a current installer record with shedding disabled, and the installer lowers the maximum before the running image is marked valid
- **THEN** the lower maximum is stored and applied, and the record stays readable by the previous image

#### Scenario: No installer maximum yet
- **WHEN** shedding settings are submitted on a unit with no installer maximum
- **THEN** they are refused as limits not set, and nothing is stored

#### Scenario: No chosen phase count yet
- **WHEN** shedding settings are submitted on a unit whose restored installer record marks the phase count as defaulted
- **THEN** they are refused as limits not set and nothing is stored, and they are accepted once the installer has stored the limits with a phase count

### Requirement: Solar settings are stored in the installer record
The solar settings SHALL be stored in the installer record: the option (off by default), reference (grid surplus), accepted grid power (0 W), hold time (300 s) and home battery (none).

#### Scenario: Record from before solar
- **WHEN** a unit starts with a host-restored installer record with solar defaults
- **THEN** the option is off, the installer limits and the shedding settings apply as stored, and no warning is exposed

#### Scenario: Unit that never used solar
- **WHEN** the option was never turned on and the installer stores new shedding settings
- **THEN** the current format retains both groups

#### Scenario: Unreadable installer record
- **WHEN** the installer record is unreadable at start and the stored mode is Solar
- **THEN** no charge starts, and mode Solar reports "option off"

### Requirement: The MQTT record holds the Home Assistant and command options
The MQTT record SHALL hold the options "Home Assistant" and "accept commands". Both SHALL default to off.

#### Scenario: Record from before the options
- **WHEN** the host restores a source MQTT record of version 1, 2, 3 or 4
- **THEN** both options are off, and every topic and connection setting is unchanged

#### Scenario: Options kept
- **WHEN** the installer turns both options on and Nova restarts
- **THEN** both are on, and every topic and connection setting is unchanged

### Requirement: An update keeps the MQTT settings
A record stored by an earlier same-major image SHALL read with every topic under its own measurement and every connection setting as stored, and the update SHALL write no record.

#### Scenario: Update with topics stored
- **WHEN** a unit with an earlier same-major MQTT record is updated
- **THEN** every topic of that record is under its own measurement, load shedding keeps its inputs, no record is written by the update, and no warning is exposed

### Requirement: The solar topics are stored in the MQTT record
The topics of battery power and solar power for the car SHALL be stored with the other measurement topics in the MQTT record. Both topics SHALL default to unset.

#### Scenario: Battery power topic stored
- **WHEN** the installer stores a battery power topic and Nova restarts
- **THEN** every topic is under its own measurement, and the broker settings are unchanged

## REMOVED Requirements

### Requirement: A user record without a session limit keeps an older format
**Reason**: Confirmed saves no longer target manual downgrades to pre-transition images.
**Migration**: Restore via the host and use same-major trial writes.

### Requirement: A user record without a schedule keeps an older format
**Reason**: A cleared schedule no longer determines the confirmed writer.
**Migration**: Use one current schema throughout compatible trials.

### Requirement: Older versions are migrated
**Reason**: The firmware starts with one extensible baseline.
**Migration**: The agent restores both test units offline using the pinned host reader.
