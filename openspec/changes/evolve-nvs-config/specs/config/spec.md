# Spec Delta

## ADDED Requirements

### Requirement: Records hold optional entries
A record SHALL hold a fixed part and optional entries, each with its own number. An absent entry SHALL read as its default, and an unknown one SHALL be ignored, both without a warning. A known entry SHALL be validated. A record whose entries are malformed or hold an invalid known value SHALL be unreadable as a whole. A start or the image mark alone SHALL NOT rewrite a readable record.

#### Scenario: Option from a newer image
- **WHEN** an image reads a record of its format version that holds an option it does not know
- **THEN** every setting it knows applies as stored, no warning is exposed, and nothing is written at start

#### Scenario: Option not stored yet
- **WHEN** an image reads a record stored before one of its options existed
- **THEN** the option has its default, and every stored setting keeps its value

#### Scenario: Malformed entries
- **WHEN** a record with a valid integrity check has an entry that is repeated, out of order, cut short, too long or of an invalid value
- **THEN** no setting of that record applies, and it follows the rules of an unreadable record of its kind

#### Scenario: Malformed credentials entry
- **WHEN** the credentials record has a valid integrity check and an entry cut short
- **THEN** Nova is in "recovery required", and no PIN can be set

#### Scenario: Off always fits
- **WHEN** the user record holds every setting and option at its longest, and mode Off is chosen
- **THEN** the record is stored within its size limit, and Nova restarts in mode Off

### Requirement: An older image drops the options it does not know
When an image writes a record that holds options it does not know, it SHALL write the settings it knows and SHALL drop the others.

#### Scenario: Edit after a rollback
- **WHEN** a new image stores an option that the previous image does not know, rolls back, the user changes the permanent limit, and the new image is installed again
- **THEN** the new limit applies, and the option has its default

### Requirement: Safety settings are never optional entries
An optional entry SHALL never carry, lower, or change the meaning of: Off, the installer maximum, the phase count, a load shedding limit, fallback or input (topic, unit, sign), a permission gate, or access. A comfort limit on a session (time, energy, state of charge, range), with whether it was reached, is not such a setting and MAY be an entry, although it closes the gate `session_limit`. An image SHALL find a record of a format version above its own unreadable.

#### Scenario: Installer record of a newer format
- **WHEN** an image reads an installer record of a format version above its own
- **THEN** the gate "installer configuration invalid" is closed, no charge starts, and a warning is exposed

### Requirement: Released formats stay readable
Nova SHALL read every format version it has released from 0x80 on, without changing the meaning of any value.

#### Scenario: Reference record
- **WHEN** the reference record of each kind, version 0x80, is loaded
- **THEN** every setting has the value it was written with

### Requirement: Storage of an earlier format is left alone
A format version from 0x01 to 0x7F is an earlier format, which Nova SHALL NOT decode. When the storage holds an intact record of an earlier format and none of version 0x80 or above, Nova SHALL write and erase no record until the storage is replaced, SHALL treat every record as unreadable, and SHALL NOT permit charging, a login or a first PIN. When it holds both, each record of an earlier format SHALL be unreadable, by the rules of its kind.

#### Scenario: Storage that was not converted
- **WHEN** Nova starts over intact records that are all of an earlier format, and a client asks for a login or a first PIN
- **THEN** charging stays inhibited, no login or first PIN succeeds, and every record is unchanged

#### Scenario: Off on storage that was not converted
- **WHEN** a user chooses mode Off on that storage
- **THEN** Nova is in mode Off, reports the settings as not saved, and writes no record

#### Scenario: Earlier and current records together
- **WHEN** the user record is of an earlier format and every other one of the current format
- **THEN** Nova starts in mode Off with the warning about lost user settings, the installer limits and the login work as stored, and the next change of a user setting is stored

#### Scenario: Damaged record
- **WHEN** a record fails its integrity check, whatever its format version reads
- **THEN** that record alone is unreadable, and the storage stays writable

### Requirement: The installer record holds the phase count
The installer record SHALL hold the charger's phase count, 1 or 3, with the installer maximum. Commissioning SHALL require it. Once stored, it SHALL apply without a restart. It SHALL change no current limit: installer and user limits stay currents per phase.

#### Scenario: Commissioning stores the phase count
- **WHEN** the installer commissions a fresh unit with 32000 mA and a phase count of 3
- **THEN** the installer record holds 32000 mA and 3 phases, and the gate opens

#### Scenario: Switch to three-phase
- **WHEN** the installer stores a phase count of 3 during a charge at 16000 mA
- **THEN** the next power and energy figures use 3 phases and the charging current stays 16000 mA

### Requirement: The MQTT settings have their own record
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

#### Scenario: Record from a newer firmware
- **WHEN** a unit starts with an MQTT record of a version above the one it knows
- **THEN** the record is unreadable: MQTT is disabled and `mqtt_config_unreadable` is exposed

### Requirement: The dynamic power limit topic is stored in the MQTT record
The MQTT record SHALL also hold the topic of the dynamic power limit, empty when not set.

#### Scenario: Topic stored
- **WHEN** the installer stores `home/meter/power_limit` as the dynamic power limit topic
- **THEN** after a restart the MQTT settings hold that topic and Nova subscribes to it

### Requirement: The installer record holds the shedding settings
The shedding settings SHALL be stored in the installer record, never in the MQTT record: enabled, power limit, current limit per phase, refresh delay, fallback and rise filter. An absent installer record SHALL read as shedding disabled, with no warning.

#### Scenario: Limits stored without shedding
- **WHEN** a fresh unit is commissioned, shedding is never set, and Nova restarts
- **THEN** shedding is disabled, the installer maximum and phase count apply as stored, and no warning is exposed

#### Scenario: MQTT record unreadable
- **WHEN** shedding is enabled with a power limit and the MQTT record is unreadable at start
- **THEN** the shedding settings still apply and the shedding fallback applies with the reason that there is no meter data source

### Requirement: The installer record holds the solar settings
The solar settings SHALL be stored in the installer record: the option (off by default), reference (grid surplus), accepted grid power (0 W), hold time (300 s) and home battery (none).

#### Scenario: Unit that never used solar
- **WHEN** the option was never turned on, the installer stores new shedding settings, and Nova restarts
- **THEN** the shedding settings apply as stored and every solar setting has its default

#### Scenario: Unreadable installer record
- **WHEN** the installer record is unreadable at start and the stored mode is Solar
- **THEN** no charge starts, and mode Solar reports "option off"

### Requirement: The MQTT record keeps the Home Assistant and command options
The MQTT record SHALL hold the options "Home Assistant" and "accept commands", both off by default.

#### Scenario: Options kept
- **WHEN** the installer turns both options on and Nova restarts
- **THEN** both are on, and every topic and connection setting is unchanged

## MODIFIED Requirements

### Requirement: A phase count not chosen by the installer is marked defaulted
Nova SHALL mark the phase count as defaulted when the installer record is unreadable, until a PUT stores an explicit count. A defaulted or unknown phase count SHALL count as 3 for any future power limit; only an explicit count SHALL count as itself.

#### Scenario: Unreadable installer record
- **WHEN** the installer record fails its integrity check at start
- **THEN** the phase count reads 1 and is marked defaulted

#### Scenario: Single-phase stored before the image mark
- **WHEN** a single-phase PUT is stored before the image mark
- **THEN** the phase count is not marked defaulted, in the same boot and after a restart

#### Scenario: Phase count stored after the damage
- **WHEN** the installer record was unreadable and the installer stores a maximum and a phase count of 1 after the image mark
- **THEN** the phase count is no longer marked defaulted, in the same boot and after a restart

### Requirement: An unreadable installer record never drops shedding silently
An unreadable installer record SHALL keep the installer maximum at 0 mA, as today, and SHALL read as shedding enabled with no limit set and the fallback `stop`, reported as `settings_unreadable`. Storing the installer limits again SHALL keep that state, across restarts, until the installer stores shedding settings; before the image mark, storing them over an unreadable record SHALL be refused as image not confirmed.

#### Scenario: Damaged installer record
- **WHEN** the installer record fails its integrity check at start
- **THEN** the gate "installer configuration invalid" is closed and the shedding state reports `settings_unreadable`

#### Scenario: Limits stored again after the damage
- **WHEN** the installer record was unreadable, the installer stores a new installer maximum and phase count, and Nova restarts
- **THEN** charging stays paused by load shedding with the reason `settings_unreadable`, until the installer stores shedding settings, enabled or not

#### Scenario: Limits over an unreadable record before the image mark
- **WHEN** the installer record is unreadable to an image not marked valid yet, and the installer stores limits, single-phase or three-phase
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
- **WHEN** the installer lowers the maximum of a three-phase unit before the running image is marked valid, and the image then rolls back
- **THEN** the lower maximum was stored and applied, and the previous image starts with it, the 3 phases and the stored shedding settings

#### Scenario: No installer maximum yet
- **WHEN** shedding settings are submitted on a unit with no installer maximum
- **THEN** they are refused as limits not set, and nothing is stored

#### Scenario: No chosen phase count yet
- **WHEN** shedding settings are submitted while the phase count is marked defaulted
- **THEN** they are refused as limits not set and nothing is stored, and they are accepted once the installer has stored the limits with a phase count

### Requirement: An update keeps the MQTT settings
A record stored by an earlier image in the same format version SHALL read with every topic under its own measurement and every connection setting as stored, and the update SHALL write no record.

#### Scenario: Update with topics stored
- **WHEN** a unit with topics and connection settings stored in the same format version is updated
- **THEN** every topic of that record is under its own measurement, load shedding keeps its inputs, no record is written by the update, and no warning is exposed

### Requirement: The solar topics are stored in the MQTT record
The topics of battery power and solar power for the car SHALL be stored with the other measurement topics in the MQTT record, both unset by default.

#### Scenario: Battery power topic stored
- **WHEN** the installer stores a battery power topic and Nova restarts
- **THEN** every topic is under its own measurement, and the broker settings are unchanged

## REMOVED Requirements

### Requirement: Older versions are migrated
**Reason**: The firmware reads one format. Only two devices hold an earlier one.
**Migration**: A transition image, installed by a normal update, converts their storage (design D6).

### Requirement: A user record without a session limit keeps an older format
**Reason**: Every image from this baseline on reads the session limit, so no older format is needed.
**Migration**: None. "Off before the mark" in `firmware-update` keeps the part about a rollback.

### Requirement: A user record without a schedule keeps an older format
**Reason**: The same, for the schedule.
**Migration**: None.

### Requirement: The installer sets the phase count
**Reason**: It described records of earlier formats, which are no longer read.
**Migration**: None. "The installer record holds the phase count" keeps the rest.

### Requirement: MQTT settings are a record of their own
**Reason**: It described records of earlier formats, which are no longer read.
**Migration**: None. "The MQTT settings have their own record" keeps the rest.

### Requirement: The MQTT record carries the dynamic power limit topic
**Reason**: It described records of earlier formats, which are no longer read.
**Migration**: None. "The dynamic power limit topic is stored in the MQTT record" keeps the rest.

### Requirement: Shedding settings are stored in the installer record
**Reason**: It described records of earlier formats, which are no longer read.
**Migration**: None. "The installer record holds the shedding settings" keeps the rest.

### Requirement: Solar settings are stored in the installer record
**Reason**: It described records of earlier formats, which are no longer read.
**Migration**: None. "The installer record holds the solar settings" keeps the rest.

### Requirement: The MQTT record holds the Home Assistant and command options
**Reason**: It described records of earlier formats, which are no longer read.
**Migration**: None. "The MQTT record keeps the Home Assistant and command options" keeps the rest.
