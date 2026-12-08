# Spec Delta

## Purpose

Keeps Nova's user settings, installer settings, network settings and credentials across restarts and firmware updates, with validation, versioning and safe defaults, so that no stored byte sequence can raise the charging current or re-enable charging.

## ADDED Requirements

### Requirement: Settings survive a restart
Nova SHALL store user settings, installer settings, network settings and credentials as separate records, and SHALL restore them at start. User settings SHALL be stored whenever the charger's settings revision changes, at most once per 1000 ms, latest value first.

#### Scenario: Limit restored after restart
- **WHEN** the user sets a permanent limit of 10000 mA, 1000 ms pass, and Nova restarts
- **THEN** the charger starts with a permanent limit of 10000 mA

#### Scenario: Slider drag coalesced
- **WHEN** the user settings change 20 times within 500 ms
- **THEN** at most one user record write happens in the next 1000 ms and it holds the last value

#### Scenario: Change survives a dropped event
- **WHEN** the event queue overflows after the user selects mode Off
- **THEN** mode Off is still stored, because storage follows the settings revision

### Requirement: Records are self-validating
Every record SHALL carry its key, a schema version and an integrity check. A record whose check fails, whose version is unknown or newer, or whose decoded values are out of range SHALL be treated as unreadable, and a warning SHALL be exposed.

#### Scenario: Corrupted byte
- **WHEN** one byte of a stored installer record is flipped
- **THEN** the record is unreadable and the warning "installer configuration unreadable" is exposed

#### Scenario: Record from a newer firmware
- **WHEN** a user record has a version above the highest version this firmware knows
- **THEN** it is treated as unreadable and is replaced at the next user settings write

#### Scenario: Arbitrary stored bytes
- **WHEN** any byte sequence up to 512 bytes is loaded as any record
- **THEN** loading returns a configuration within every valid range, without panic

### Requirement: Older versions are migrated
Nova SHALL read every record version it has ever released and convert it to the current schema without changing the meaning of any value.

#### Scenario: Released version decodes
- **WHEN** the golden version-1 user record with mode Off and 12000 mA is loaded
- **THEN** the restored settings are mode Off and 12000 mA

### Requirement: Missing records use fresh defaults
A missing record SHALL mean a fresh unit: the installer maximum is 0 mA, user settings are mode Normal with no temporary limit and a user limit that follows the installer maximum until a user record is first stored, the network has no Wi-Fi station credentials, and no installer PIN is set.

#### Scenario: Fresh unit does not charge
- **WHEN** Nova starts with no stored records and a vehicle is connected
- **THEN** the gate "installer configuration invalid" is closed and no charge is requested

#### Scenario: Commissioning opens the gate
- **WHEN** the installer stores a maximum of 32000 mA on a fresh unit
- **THEN** the gate opens, the user limit becomes 32000 mA and the accepted user limit range is 6000 to 32000 mA

### Requirement: Unreadable records fail safe
An unreadable installer record SHALL yield an installer maximum of 0 mA. An unreadable user record SHALL yield mode Off, a permanent limit of 6000 mA and no temporary limit. Neither SHALL cause a resume, a boot-lock release or a higher current.

#### Scenario: Unreadable user record
- **WHEN** the stored user record is unreadable and the installer maximum is 32000 mA
- **THEN** the charger starts in mode Off with a 6000 mA permanent limit and a warning is exposed

#### Scenario: Unreadable installer record while charging
- **WHEN** Nova restarts during a charge and the installer record is unreadable
- **THEN** the charge is paused and the closed gate "installer configuration invalid" is reported

### Requirement: Installer settings are validated
Nova SHALL accept an installer maximum of 6000 to 80000 mA, a heartbeat interval of 1 to 60 s and a nominal voltage of 100000 to 260000 mV, and SHALL refuse other values with the field name and its bounds, storing nothing.

#### Scenario: Installer maximum too high
- **WHEN** an installer maximum of 100000 mA is submitted
- **THEN** it is refused with field "max_current_ma" and bounds 6000 to 80000 mA, and the stored record is unchanged

#### Scenario: Heartbeat interval zero
- **WHEN** a heartbeat interval of 0 s is submitted
- **THEN** it is refused, because 0 would disable the controller heartbeat

### Requirement: Installer maximum bounds the user limits
After an installer maximum is stored, Nova SHALL clamp the user's permanent and temporary limits into 6000 mA to the new maximum and SHALL store the clamped values.

#### Scenario: Installer lowers the maximum
- **WHEN** the user limit is 32000 mA and the installer stores a maximum of 16000 mA
- **THEN** the charger uses 16000 mA for the user limit and the stored user record becomes 16000 mA

### Requirement: Installer and network changes are stored before they apply
A change to installer, network or credential settings SHALL take effect only after its record was written successfully. A failed write SHALL leave both the running and the stored settings unchanged and SHALL be reported.

#### Scenario: Storage failure on installer change
- **WHEN** the installer submits a maximum of 16000 mA and the write fails
- **THEN** the charger keeps its previous maximum and a storage error is reported

### Requirement: Failed user writes are retried
A failed user settings write SHALL be retried at least every 1000 ms with the latest settings, and the warning "settings not saved" SHALL be exposed until a write succeeds.

#### Scenario: Write recovers
- **WHEN** a user settings write fails once and the next attempt succeeds
- **THEN** the stored record holds the latest settings and the warning is cleared

### Requirement: Secrets are never readable through Nova interfaces
The Wi-Fi password, the MQTT password and the installer PIN hash SHALL NOT appear in any API response, event, log or diagnostic output. Interfaces SHALL report only whether each secret is set. The PIN SHALL be stored only as a salted hash.

#### Scenario: Configuration read
- **WHEN** the network configuration is read for display with a Wi-Fi password stored
- **THEN** the result contains "wifi_psk_set": true and no password bytes

#### Scenario: Debug output
- **WHEN** a network configuration value is formatted for logging
- **THEN** the password field is rendered as "<redacted>"

### Requirement: Factory reset erases every record
A factory reset SHALL erase every Nova record and restart Nova, which then behaves as a fresh unit.

#### Scenario: Reset during a charge
- **WHEN** a factory reset is performed while charging
- **THEN** after the restart no record exists, the installer PIN is unset, and the charge stays paused until the installer stores a maximum
