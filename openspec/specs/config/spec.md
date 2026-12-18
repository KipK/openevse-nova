# config Specification

## Purpose

Keeps Nova's user settings, installer settings, system settings and credentials across restarts and firmware updates, with validation, versioning and safe defaults, so that no stored byte sequence or interrupted operation can raise the charging current, re-enable charging, or reopen the installer claim.

## Requirements

### Requirement: Settings survive a restart
Nova SHALL store user settings, installer settings, system settings and credentials as separate records and restore them at start. User settings SHALL be stored whenever they differ in value from the last stored settings, latest value first: a change to Off within 1000 ms (except as in "Storage latency when heap is low"), a change to Normal within 1000 ms but at most once per 10000 ms, a limit-only change within 30000 ms.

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

### Requirement: Storage latency when heap is low
While a store in flight compacts the storage with fewer than its 24 hot read cache lines because free heap is low, a change to Off or to Normal SHALL be stored within 5000 ms of the change (for Normal, or at the end of the Normal floor, whichever is later), counted from the change and including any user store already in flight, a provisional bound until measured on the target (owner decision 2026-12-12). The failed-write retry and the other bounds keep their values.

#### Scenario: Off stored late when heap is low
- **WHEN** the user sets mode Off while a store that compacts the storage runs with fewer than 24 read cache lines, a store of mode Normal included
- **THEN** mode Off is stored within 5000 ms of the change

### Requirement: Off applies before it is stored
A change to Off SHALL take effect on the charger without waiting for any store: each time its request is ready to run, it SHALL wait at most one yield period of the storage task (that period including any flash operation that runs in it without an await), and the control turn that applies it SHALL be delayed only by the flash operations that run during it, each holding the control core for one operation. Only its persistence across a restart MAY be delayed.

#### Scenario: Off during a slow store
- **WHEN** the user sets mode Off while a store that compacts the storage runs with no read cache
- **THEN** the charger is set to Off before that store ends

### Requirement: Records are self-validating
Every record SHALL carry its key, a schema version and an integrity check. A record whose check fails, whose version is unknown or newer, or whose values are outside their absolute valid range SHALL be unreadable, and a warning SHALL be exposed. A user limit above the installer maximum but within 6000 to 80000 mA SHALL stay readable.

#### Scenario: Corrupted byte
- **WHEN** one byte of a stored installer record is flipped
- **THEN** the record is unreadable and the warning "installer configuration unreadable" is exposed

#### Scenario: Record from a newer firmware
- **WHEN** a user record has a version above the highest version this firmware knows
- **THEN** it is treated as unreadable and is replaced at the next user settings write

#### Scenario: Stored limit above the installer maximum
- **WHEN** the user record holds 40000 mA and the installer maximum is 32000 mA
- **THEN** the record is readable and the charger clamps the limit to 32000 mA

#### Scenario: Arbitrary stored bytes
- **WHEN** any byte sequence up to 1024 bytes, including envelopes with a valid integrity check, is loaded as any record
- **THEN** loading returns a configuration within every valid range, without panic

### Requirement: Older versions are migrated
Nova SHALL read every record version it has ever released and convert it to the current schema without changing the meaning of any value.

#### Scenario: Released version decodes
- **WHEN** the golden version-1 user record with mode Off and 12000 mA is loaded
- **THEN** the restored settings are mode Off and 12000 mA

### Requirement: A unit without installer record is fresh
When no installer record is present, the installer maximum SHALL be 0 mA, user settings SHALL be the stored ones or else mode Normal with a limit following the installer maximum, and the unit SHALL be unclaimed only if no credentials record is present. Commissioning, meaning storing an installer maximum while no readable one is stored, SHALL require a claimed unit and SHALL write the user record before the installer record.

#### Scenario: Fresh unit does not charge
- **WHEN** Nova starts with no stored records and a vehicle is connected
- **THEN** the gate "installer configuration invalid" is closed and no charge is requested

#### Scenario: Commissioning opens the gate
- **WHEN** the installer stores a maximum of 32000 mA on a fresh unit
- **THEN** the user record is written first with 32000 mA, then the installer record, the gate opens, and 30000 ms later both the running and the stored permanent limit are 32000 mA

#### Scenario: Commissioning needs a claimed unit
- **WHEN** an installer maximum is staged on a unit without credentials
- **THEN** it is refused and nothing is stored

#### Scenario: Unreadable installer record replaced
- **WHEN** the installer record is unreadable and the installer stores a maximum of 20000 mA
- **THEN** the user record is written first with 20000 mA, then the installer record, and the running permanent limit is 20000 mA

#### Scenario: Power cut during commissioning
- **WHEN** power is lost after the user record and before the installer record is written
- **THEN** after restart the unit is fresh, the gate is closed, and commissioning can be repeated

### Requirement: Unreadable or missing records fail safe
With an installer record present, a missing or unreadable user record SHALL yield mode Off, 6000 mA and no temporary limit. An unreadable installer record SHALL yield an installer maximum of 0 mA. None SHALL cause a resume, a boot-lock release or a higher current. While the installer maximum is 0 mA, the clamped user limits SHALL NOT replace the stored ones.

#### Scenario: Unreadable user record
- **WHEN** the stored user record is unreadable and the installer maximum is 32000 mA
- **THEN** the charger starts in mode Off with a 6000 mA permanent limit and a warning is exposed

#### Scenario: Missing user record on a commissioned unit
- **WHEN** the installer record is present and no user record exists
- **THEN** the charger starts in mode Off with a 6000 mA permanent limit and a warning is exposed

#### Scenario: Unreadable installer record while charging
- **WHEN** Nova restarts during a charge and the installer record is unreadable
- **THEN** the charge is paused and the closed gate "installer configuration invalid" is reported

#### Scenario: Stored user limit kept while the installer record is unreadable
- **WHEN** the installer record is unreadable, the stored user limit is 16000 mA, and the user switches to mode Off
- **THEN** the user record stored afterwards is mode Off with 16000 mA, never the clamped 6000 mA

### Requirement: Lost credentials never reopen the claim
If the credentials record is unreadable, from a newer version, or missing while an installer record is present, Nova SHALL enter "recovery required": no PIN can be set, no installer login succeeds, and only a physical erase of the configuration storage recovers.

#### Scenario: Corrupted credentials on a commissioned unit
- **WHEN** the credentials record is unreadable and the installer maximum is 32000 mA
- **THEN** the state reports PIN status "recovery_required", setting a first PIN is refused, and charging continues within 32000 mA

#### Scenario: Credentials missing on a commissioned unit
- **WHEN** the installer record is present and no credentials record exists
- **THEN** the PIN status is "recovery_required", not unclaimed

### Requirement: Installer and system settings are validated
Nova SHALL accept an installer maximum of 6000 to 80000 mA and a nominal voltage of 100000 to 260000 mV, and SHALL refuse other values with the field name and its bounds, storing nothing. The controller heartbeat interval SHALL NOT be configurable in this version.

#### Scenario: Installer maximum too high
- **WHEN** an installer maximum of 100000 mA is submitted
- **THEN** it is refused with field "max_current_ma" and bounds 6000 to 80000 mA, and the stored record is unchanged

#### Scenario: Voltage too low
- **WHEN** a nominal voltage of 50000 mV is submitted
- **THEN** it is refused with field "nominal_voltage_mv" and bounds 100000 to 260000 mV

### Requirement: Extra host names are validated
The system settings SHALL hold 0 to 4 extra host names, each 1 to 64 bytes of lowercase RFC 1123 labels joined by single dots, whose last label is not all digits, and which is neither localhost nor local nor under .localhost or .local, nor one of localhost.localdomain, localhost4, localhost6, ip6-localhost and ip6-loopback or under them. Any other list SHALL be refused with the field "extra_host_names", storing nothing.

#### Scenario: Extra host names accepted
- **WHEN** system settings with the extra host names "nova.lan", "nova.fritz.box", "evse" and "xn--borne-6ta.example.org" are submitted
- **THEN** they are stored and restored unchanged after a restart

#### Scenario: Invalid extra host name
- **WHEN** system settings with any one of the extra host names "Nova.lan", "nova.lan.", "192.168.1.20", "localhost", "dev.localhost", "localhost.localdomain", "localhost6", "ip6-localhost", "local", "garage.local", "-nova.lan", "nova..lan" or a 65-byte name are submitted
- **THEN** each is refused with field "extra_host_names" and length bounds 1 to 64, and the stored record is unchanged

#### Scenario: Too many extra host names
- **WHEN** system settings with 5 extra host names are submitted
- **THEN** they are refused with field "extra_host_names" and the stored record is unchanged

### Requirement: Stored extra host names never cost the system settings
A stored system record that decodes but whose extra host names break the current rule SHALL stay readable with an empty extra host name list, and the warning "extra_host_names_dropped" SHALL be exposed until the next successful system write. A system record that does not decode SHALL stay unreadable.

#### Scenario: Stored extra host name outside the rule
- **WHEN** a system record with a valid integrity check, a stored Wi-Fi network and the extra host names ["nova.lan", "localhost"] is loaded
- **THEN** the Wi-Fi, hostname, voltage and SNTP settings are restored, the extra host names are empty, and the warning "extra_host_names_dropped" is exposed

#### Scenario: Stored system record that does not decode
- **WHEN** a system record with a valid integrity check holds 5 extra host names
- **THEN** the record is unreadable and the system fail-safe values apply

### Requirement: Installer maximum applies in place and bounds user limits
After an installer maximum is stored, Nova SHALL apply it to the running charger without a restart and SHALL store the user limits clamped into 6000 mA to the new maximum.

#### Scenario: Installer lowers the maximum
- **WHEN** the user limit is 32000 mA during a charge and the installer stores a maximum of 16000 mA
- **THEN** the next control command sets 16 A and the stored user record becomes 16000 mA

### Requirement: Installer, system and credential changes are stored before they apply
A change to installer, system or credential settings SHALL take effect only after its record was written successfully; a failed write SHALL leave running and stored settings unchanged and be reported. Exception: an installer maximum below the one currently applied SHALL apply even if its write fails, with a warning and retries of the latest accepted value at least every 1000 ms. System settings SHALL apply at the next restart, except the station network of a Wi-Fi join.

#### Scenario: Storage failure on an installer increase
- **WHEN** the installer maximum is 16000 mA, the installer submits 32000 mA and the write fails
- **THEN** the charger keeps 16000 mA and a storage error is reported

#### Scenario: Storage failure on an installer decrease
- **WHEN** the installer maximum is 32000 mA, the installer submits 16000 mA and the write fails
- **THEN** the charger applies 16000 mA at once, the warning "installer configuration not saved" is exposed, and the write is retried until it succeeds

#### Scenario: Retry superseded by a later change
- **WHEN** a 16000 mA decrease is applied unsaved and the installer then stores 20000 mA before a retry succeeds
- **THEN** the stored and applied maximum both end at 20000 mA

### Requirement: Failed user writes are retried
A failed user settings write SHALL be retried at least every 1000 ms with the latest settings, and the warning "settings not saved" SHALL be exposed until a write succeeds.

#### Scenario: Write recovers
- **WHEN** a user settings write fails once and the next attempt succeeds
- **THEN** the stored record holds the latest settings and the warning is cleared

### Requirement: Restarts never raise settings
For any sequence of settings changes, write failures and power cuts, the settings the charger applies after a restart SHALL be the last successfully stored records, as clamped by the charger, or the fail-safe values. They SHALL never be mode Normal from an unreadable record, and the applied limit SHALL never exceed the stored installer maximum.

#### Scenario: Random power cuts
- **WHEN** random commands, installer, system and credential changes, factory resets, write failures and power cuts at any write or erase are applied and Nova restarts
- **THEN** the applied settings equal the last completed write of each record as clamped by the charger, or its fail-safe value

### Requirement: Secrets are never readable through Nova interfaces
The Wi-Fi password, the MQTT password and the installer PIN hash SHALL NOT appear in any API response, event, log or diagnostic output. Interfaces SHALL report only whether each secret is set. The PIN SHALL be stored only as a salted hash.

#### Scenario: Configuration read
- **WHEN** the system configuration is read for display with a Wi-Fi password stored
- **THEN** the result contains "wifi_psk_set": true and no password bytes

#### Scenario: Debug output
- **WHEN** a system configuration value is formatted for logging
- **THEN** the password field is rendered as "<redacted>"

### Requirement: Factory reset erases in a safe order
A factory reset SHALL store mode Off, then erase the installer, user, system, access-point password and credentials records in that order, retrying a failed step until it succeeds, then restart Nova. An interrupted reset SHALL never leave a unit commissioned and unclaimed, nor charge once mode Off is stored. User commands SHALL be refused while it runs, and a step that keeps failing SHALL be reported.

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
- **THEN** no record exists, the unit is unclaimed, and no charge is requested until commissioning

### Requirement: A Wi-Fi join stores the station network only after it joined
The station SHALL try the network of a Wi-Fi join before it is written. Nova SHALL adopt that network, without a restart, only once its `system` record is written. A failed join or a refused write SHALL leave the stored network unchanged and the station back on it.

#### Scenario: Wi-Fi join adopted without a restart
- **WHEN** the station joined the network of a Wi-Fi join and the `system` record with that network is written
- **THEN** that network is the stored network and the station stays on it, with no restart

#### Scenario: Wi-Fi join write refused
- **WHEN** the station joined the network of a Wi-Fi join and the write of the `system` record is refused
- **THEN** the stored network is unchanged and the station returns to it
