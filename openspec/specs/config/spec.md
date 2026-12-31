# config Specification

## Purpose

Keeps Nova's user settings, installer settings, system settings and credentials across restarts and firmware updates, with validation, versioning and safe defaults, so that no stored byte sequence or interrupted operation can raise the charging current, re-enable charging, or reopen the installer claim.

## Requirements

### Requirement: Settings survive a restart
Nova SHALL store user settings, installer settings, system settings and credentials as separate records and restore them at start. User settings that differ in value from the stored ones SHALL be stored, latest first: a change to Off within 1000 ms (except "Storage latency when heap is low"), Normal to Scheduled or Solar and Scheduled to Solar within 1000 ms, any other change of mode within 1000 ms but at most once per 10000 ms, restarts aside, a limit or schedule change within 30000 ms.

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

#### Scenario: Solar right after Scheduled
- **WHEN** mode Scheduled was stored 2 s ago, in a slot, the user sets mode Solar, and power is lost 1500 ms later
- **THEN** Nova starts in mode Solar and buys nothing in the slot

#### Scenario: Scheduled right after Solar
- **WHEN** mode Solar was stored 2 s ago, the user sets mode Scheduled, and power is lost 1500 ms later
- **THEN** Nova starts in mode Solar; without the power cut, mode Scheduled is stored 10000 ms after mode Solar was

#### Scenario: Flood of all modes
- **WHEN** the mode goes round Normal, Scheduled, Solar and Off, one change every 100 ms for 60000 ms, then stays Off
- **THEN** at most 29 user record writes happen, and the stored mode is Off 1000 ms after the last change

#### Scenario: Mode Solar restored
- **WHEN** the user sets mode Solar and Nova restarts 1500 ms later
- **THEN** Nova starts in mode Solar

#### Scenario: Mode Scheduled restored
- **WHEN** the user sets mode Scheduled and Nova restarts 1500 ms later
- **THEN** Nova starts in mode Scheduled with the stored slots, and waits for the time

### Requirement: Storage latency when heap is low
While a store in flight compacts the storage with fewer than its 24 hot read cache lines because free heap is low, a change of mode SHALL be stored within 5000 ms of the change (to a mode other than Off, or at the end of the Normal floor, whichever is later), counted from the change and including any user store already in flight, a provisional bound until measured on the target (owner decision 2026-12-12). The failed-write retry and the other bounds keep their values.

#### Scenario: Off stored late when heap is low
- **WHEN** the user sets mode Off while a store that compacts the storage runs with fewer than 24 read cache lines, a store of mode Normal included
- **THEN** mode Off is stored within 5000 ms of the change

#### Scenario: Scheduled stored late when heap is low
- **WHEN** the user sets mode Scheduled more than 10000 ms after the last change of mode, while such a store runs
- **THEN** mode Scheduled is stored within 5000 ms of the change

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
With an installer record present, a missing or unreadable user record SHALL yield mode Off, 6000 mA and no temporary limit. An unreadable installer record SHALL yield an installer maximum of 0 mA. None SHALL cause a resume, an `$SB` that ends a pause or a higher current. While the installer maximum is 0 mA, the clamped user limits SHALL NOT replace the stored ones.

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
If the credentials record is unreadable, from a newer version, or missing while an installer record is present, Nova SHALL enter "recovery required": no PIN can be set, no installer login succeeds, and only a factory reset by the button of the Wi-Fi board or a physical erase of the configuration storage recovers.

#### Scenario: Corrupted credentials on a commissioned unit
- **WHEN** the credentials record is unreadable and the installer maximum is 32000 mA
- **THEN** the state reports PIN status "recovery_required", setting a first PIN is refused, and charging continues within 32000 mA

#### Scenario: Credentials missing on a commissioned unit
- **WHEN** the installer record is present and no credentials record exists
- **THEN** the PIN status is "recovery_required", not unclaimed

### Requirement: Installer and system settings are validated
Nova SHALL accept an installer maximum of 6000 to 80000 mA, a phase count of 1 or 3, and a nominal voltage of 100000 to 260000 mV, and SHALL refuse other values with the field name and its bounds, storing nothing. The nominal voltage is the voltage per phase, line to neutral in three-phase. The controller heartbeat interval SHALL NOT be configurable in this version.

#### Scenario: Installer maximum too high
- **WHEN** an installer maximum of 100000 mA is submitted
- **THEN** it is refused with field "max_current_ma" and bounds 6000 to 80000 mA, and the stored record is unchanged

#### Scenario: Voltage too low
- **WHEN** a nominal voltage of 50000 mV is submitted
- **THEN** it is refused with field "nominal_voltage_mv" and bounds 100000 to 260000 mV

#### Scenario: Two phases
- **WHEN** a phase count of 2 is submitted
- **THEN** it is refused with field "phases" and the allowed values 1 and 3, and the stored record is unchanged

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
A stored system record that decodes but whose extra host names break the current rule SHALL stay readable with an empty extra host name list, and the warning "extra_host_names_dropped" SHALL be exposed until the extra host names are stored again, an empty list included. A store of another system setting, or a restart, SHALL NOT clear it. A system record that does not decode SHALL stay unreadable.

#### Scenario: Stored extra host name outside the rule
- **WHEN** a system record with a valid integrity check, a stored Wi-Fi network and the extra host names ["nova.lan", "localhost"] is loaded
- **THEN** the Wi-Fi, hostname, voltage and SNTP settings are restored, the extra host names are empty, and the warning "extra_host_names_dropped" is exposed

#### Scenario: Stored system record that does not decode
- **WHEN** a system record with a valid integrity check holds 5 extra host names
- **THEN** the record is unreadable and the system fail-safe values apply

#### Scenario: Another setting stored after names were dropped
- **WHEN** "extra_host_names_dropped" is exposed, the voltage is stored and Nova restarts
- **THEN** the warning is still exposed, and it goes once an empty list of extra host names is stored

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
A factory reset SHALL store mode Off, then erase session history, energy meter, installer, user, system, MQTT, vehicle, RFID, input token, access-point password and credentials records in order, retrying until successful (at most 3 attempts for history), then restart Nova. An interrupted reset SHALL never leave a unit commissioned and unclaimed, nor charge once mode Off is stored. User commands SHALL be refused meanwhile, and a step that keeps failing SHALL be reported.

#### Scenario: Reset interrupted after mode Off is stored
- **WHEN** power is lost after the Off user record is stored and before the installer record is erased
- **THEN** after restart the unit is commissioned and claimed, in mode Off, and no charge is requested

#### Scenario: Reset step keeps failing
- **WHEN** the store of mode Off or the erase of a record fails 3 times in a row during a factory reset
- **THEN** the warning "reset stalled" is exposed, the step is retried every 1000 ms, and no later step runs before it succeeds

#### Scenario: Reset interrupted after the installer record
- **WHEN** power is lost after the installer record is erased and before the credentials record is erased
- **THEN** after restart the gate is closed, the PIN is still required, and no claim is possible

#### Scenario: Reset completed
- **WHEN** a factory reset completes
- **THEN** no record exists, the unit is unclaimed, the energy meter reads 0 Wh, MQTT is disabled, no input token or input source is set, and no charge is requested until commissioning

#### Scenario: Meter erased by the reset
- **WHEN** a factory reset completes on a unit whose meter held 1235000 Wh
- **THEN** after the restart the total energy is 0 Wh and the warning `energy_meter_unreadable` is not exposed

#### Scenario: MQTT password erased by the reset
- **WHEN** a factory reset completes on a unit with an MQTT password stored
- **THEN** after the restart `password_set` is false and no MQTT connection is attempted

#### Scenario: History that cannot be erased
- **WHEN** the erase of a history sector fails 3 times in a row during a factory reset
- **THEN** the reset goes on with the next step, and the warning "reset stalled" is not exposed

#### Scenario: Badges erased
- **WHEN** a factory reset finishes after badges and remote start were set
- **THEN** the list is empty, both options are off and commissioning is still required

### Requirement: A Wi-Fi join stores the station network only after it joined
The station SHALL try the network of a Wi-Fi join before it is written. Nova SHALL adopt that network, without a restart, only once its `system` record is written. A failed join or a refused write SHALL leave the stored network unchanged and the station back on it.

#### Scenario: Wi-Fi join adopted without a restart
- **WHEN** the station joined the network of a Wi-Fi join and the `system` record with that network is written
- **THEN** that network is the stored network and the station stays on it, with no restart

#### Scenario: Wi-Fi join write refused
- **WHEN** the station joined the network of a Wi-Fi join and the write of the `system` record is refused
- **THEN** the stored network is unchanged and the station returns to it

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

### Requirement: An unreadable MQTT record disables MQTT
An unreadable MQTT record SHALL read as an absent one, plus the warning `mqtt_config_unreadable` until a store succeeds. It SHALL NOT block the mark of a new image.

#### Scenario: Damaged record
- **WHEN** the MQTT record fails its integrity check at start
- **THEN** MQTT is disabled, `mqtt_config_unreadable` is exposed, and a new image can still be marked valid

### Requirement: MQTT connection settings are validated
Nova SHALL refuse MQTT settings that break any of these rules, naming the field and storing nothing:
- the host is 1–64 bytes, an IPv4 address or a DNS name, and is required when MQTT is enabled;
- the port is 1–65535;
- the protocol is `5` or `3.1.1`;
- the client id is 1–23 characters of letters, digits, `_` and `-`, or empty for the default;
- the user is at most 32 bytes, without a NUL byte;
- the password is at most 64 bytes, without a NUL byte, and only with a user.

#### Scenario: Password without user
- **WHEN** a password is submitted with an empty user
- **THEN** the settings are refused naming the password

#### Scenario: Local host name
- **WHEN** the installer submits `homeassistant.local` as the broker host
- **THEN** the settings are refused naming the host (mDNS resolution is out of v1), and nothing is stored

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

### Requirement: MQTT settings apply without a restart once stored
A change of MQTT settings SHALL take effect only after its record was written successfully, without a restart. A failed write SHALL leave running and stored settings unchanged and SHALL be reported. Before the running image is marked valid, a change SHALL be refused and never queued. Messages received on a measurement topic SHALL never cause a record write.

#### Scenario: Broker changed
- **WHEN** the installer stores another broker host while connected
- **THEN** the session to the old broker ends and Nova connects to the new one, without a restart

#### Scenario: Store fails
- **WHEN** the MQTT record write fails
- **THEN** the session continues with the previous settings and a storage error is reported

#### Scenario: Before the image mark
- **WHEN** MQTT settings are submitted before the running image is marked valid
- **THEN** they are refused as image not confirmed, and nothing is stored or queued

### Requirement: Nothing of the MQTT kind is written before the image mark
Until the running image is marked valid, Nova SHALL write no item of the MQTT record kind while the record map holds none, including the empty items the record map writes to keep every record present and the erase of an absent MQTT record by a factory reset, so that the image it may roll back to never finds an item it does not know. After the mark, the first store SHALL give the MQTT kind its item like every other kind.

#### Scenario: Rollback after an interrupted trial boot
- **WHEN** a new image stores mode Off before it is marked, a collection of the map is cut by a power loss, and the bootloader rolls back to the previous image
- **THEN** the map holds no MQTT item, and the previous image reads every record it knows

#### Scenario: Factory reset before the mark
- **WHEN** a factory reset runs before the image mark on a unit that never stored MQTT settings
- **THEN** the reset completes and no MQTT item is written

#### Scenario: MQTT record already on flash before the mark
- **WHEN** the map holds an MQTT item from an earlier marked run, and a store or a factory reset runs before the mark
- **THEN** MQTT items are erased and poisoned like those of any record, and a damaged newest MQTT item never reads as an older version

#### Scenario: Power cut in the first collection after the mark
- **WHEN** the first store after the image mark collects a page before the MQTT kind has an item, and power is lost while the emptied page is being erased
- **THEN** after the restart every record reads as it did before the store or with that store, and the record map accepts writes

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
- **WHEN** the installer lowers the maximum of a three-phase unit before the running image is marked valid, and the image then rolls back
- **THEN** the lower maximum was stored and applied, and the previous image starts with it, the 3 phases and the stored shedding settings

#### Scenario: No installer maximum yet
- **WHEN** shedding settings are submitted on a unit with no installer maximum
- **THEN** they are refused as limits not set, and nothing is stored

#### Scenario: No chosen phase count yet
- **WHEN** shedding settings are submitted while the phase count is marked defaulted
- **THEN** they are refused as limits not set and nothing is stored, and they are accepted once the installer has stored the limits with a phase count

### Requirement: MQTT connection and measurement settings do not overwrite each other
The MQTT settings SHALL have two parts, stored together: the connection (enabled, host, port, protocol, client id, user, password, base topic, the "Home Assistant" and "accept commands" options) and the measurements (the HTTP selections, topics including the dynamic power limit, and the retained-values option). A store of one part SHALL keep the other part exactly as stored. A store of either part SHALL be a change of the MQTT settings.

#### Scenario: Connection stored
- **WHEN** six topics and "use retained values" on are stored, and the installer stores another broker host
- **THEN** after a restart the six topics are unchanged, each under its own measurement, and "use retained values" is still on

#### Scenario: Measurements stored
- **WHEN** a broker with a password is stored and the installer stores another grid power topic
- **THEN** after a restart the host, the user, the password and the base topic are unchanged, and Nova subscribes to the new topic

#### Scenario: Measurements stored before any connection
- **WHEN** a fresh unit has no MQTT record and the installer stores a grid power topic
- **THEN** the topic is kept, the connection settings read as their defaults, and MQTT stays disabled

#### Scenario: Power cut during a store
- **WHEN** power is lost while one part is being stored
- **THEN** after the restart both parts read as before the store, or both read as after it

#### Scenario: Two stores at once
- **WHEN** a store of one part is running and a store of the other part is requested
- **THEN** the second is refused as busy, and nothing of it is stored

### Requirement: The base topic never covers a stored measurement topic
A change of the connection settings SHALL be refused, naming the base topic and storing nothing, when a stored measurement topic, the dynamic power limit included, would be under the new base topic.

#### Scenario: Base topic above a stored topic
- **WHEN** the grid power topic `home/meter/power` is stored and the installer submits the base topic `home/meter`
- **THEN** the settings are refused naming the base topic, and nothing is stored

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

### Requirement: MQTT texts that do not fit together are refused as such
When every MQTT setting is valid but the whole record would be longer than its limit, the store SHALL be refused with an error of its own that gives the number of bytes to remove, for either part, before anything is stored.

#### Scenario: Everything at its longest
- **WHEN** all connection texts are at their longest and eight topics of 52 bytes are submitted
- **THEN** the store is refused as too long by 98 bytes, and the settings in force are unchanged

#### Scenario: Usual lengths
- **WHEN** host, client id, user, password and base topic take 117 bytes together
- **THEN** eight topics of 52 bytes are stored

### Requirement: The session limit is stored with the user settings
The session limit SHALL be part of the user record: its kind, its value, the session value it counts from, and whether it was reached. A change of it alone SHALL be stored like a limit-only change, within 30000 ms. It SHALL never delay or prevent a change to mode Off, and SHALL be stored as set while the installer maximum is 0 mA. A missing or unreadable user record SHALL yield no session limit.

#### Scenario: Limit stored
- **WHEN** a session limit of 10000 Wh is set and Nova restarts 31000 ms later
- **THEN** the limit is in force after the restart

#### Scenario: Off right after a limit
- **WHEN** a session limit is set and mode Off follows 100 ms later, with at least the 24 hot read cache lines available to storage
- **THEN** mode Off is stored within 1000 ms, with the limit in the same record

#### Scenario: Limit out of range in the record
- **WHEN** the stored record holds a session limit outside its range or of an unknown kind
- **THEN** the record is unreadable and Nova starts by the rules of "Unreadable or missing records fail safe"

### Requirement: A reached session limit is stored at once
A session limit that becomes reached SHALL be stored at once, and a planned restart SHALL wait for that write as for a change of mode.

#### Scenario: Restart right after the limit is reached
- **WHEN** a limit is reached and a planned restart that waited for the end of the charge follows 1000 ms later
- **THEN** the limit is stored as reached before the restart, and the charge does not start after it

### Requirement: The schedule is stored with the user settings
Whether the schedule is on, its slots, the sun option, the goal, the time zone and the random start window SHALL be part of the user record. A change SHALL apply at once and be stored within 30000 ms, latest value first. It SHALL never delay or prevent a change to mode Off. An unreadable user record SHALL yield no schedule, no time zone, and mode Off.

#### Scenario: Schedule stored
- **WHEN** a schedule is saved and Nova restarts 31000 ms later
- **THEN** its slots, options, time zone and random start window are unchanged

#### Scenario: Schedule saved every second
- **WHEN** a client saves a different schedule every 1000 ms for 600000 ms
- **THEN** at most 21 user record writes happen, and the last holds the latest value

#### Scenario: Mode Scheduled right after the schedule
- **WHEN** a client turns the schedule on, sets mode Scheduled 100 ms later, and power is lost 1500 ms after that
- **THEN** Nova starts with both, never in mode Scheduled without its slots

#### Scenario: Off right after a schedule
- **WHEN** a schedule is saved and mode Off follows 100 ms later, with at least the 24 hot read cache lines available to storage
- **THEN** mode Off is stored within 1000 ms, with the schedule in the same record

#### Scenario: Damaged slot
- **WHEN** the stored record holds a slot or a time zone that the API would refuse
- **THEN** the record is unreadable and Nova starts by the rules of "Unreadable or missing records fail safe"

#### Scenario: Schedule stored by an earlier image
- **WHEN** Nova starts with a user record written before the random start window existed
- **THEN** the schedule is as stored and the window is 0

#### Scenario: Older image after a rollback
- **WHEN** a window of 30 min is stored and an image that does not know it runs
- **THEN** the schedule applies as stored and each charge starts at the planned time of its slot

### Requirement: No record pairs mode Scheduled with a missing schedule
A user record SHALL never hold mode Scheduled with a schedule that is off, or that has no slot or no time zone: mode Off SHALL be written in its place, at once, with the latest schedule. A stored record that holds such a pair SHALL be unreadable.

#### Scenario: Both accepted at once
- **WHEN** a change to mode Scheduled and a schedule turned off are accepted in the same control turn, reach storage in either order, and power is lost after any of the writes that follow
- **THEN** no record holds the pair, and Nova starts in the mode stored before, or in mode Off

#### Scenario: Schedule turned on again
- **WHEN** mode Off was written in place of mode Scheduled and the user turns a schedule on
- **THEN** mode Scheduled is stored with that schedule, and Off is still stored within 1000 ms when it is chosen

#### Scenario: Pair in the stored record
- **WHEN** the stored record holds mode Scheduled and a schedule without a slot
- **THEN** Nova starts by the rules of "Unreadable or missing records fail safe"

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

### Requirement: The base topic stays out of the topics of others
A store of the connection settings whose base topic is `homeassistant`, is under it, or ends with the level `set`, SHALL be refused as an invalid base topic. A record that already holds such a base topic SHALL still be read as stored.

#### Scenario: Base topic refused
- **WHEN** the installer stores the base topic `homeassistant`
- **THEN** the store is refused, naming the base topic, and nothing is stored

#### Scenario: Base topic among the commands of another charger
- **WHEN** the installer stores the base topic `nova/set`
- **THEN** the store is refused, naming the base topic, and nothing is stored

#### Scenario: Stored before this rule
- **WHEN** a unit whose stored base topic is `homeassistant/nova` is updated
- **THEN** MQTT connects with that base topic and no warning is exposed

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
An optional entry SHALL never carry, lower, or change the meaning of: Off, the installer maximum, the phase count, a load shedding limit, fallback or input (topic, unit, sign), a permission gate, or access. Exceptions: "Settings that may be optional entries". An image SHALL find a record of a format version above its own unreadable.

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

### Requirement: The vehicle topics have their own record
The four vehicle topics, HTTP selections and the unit of the range SHALL be stored in a record of their own. An absent or unreadable record SHALL read as no vehicle source, in km, and SHALL change no other setting. A store SHALL be kept across restarts and updates.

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

### Requirement: A lost voltage stays visible until it is stored
When the stored system record is unreadable, Nova SHALL use the default voltage and expose the warning "system_config_unreadable" until the voltage is stored, the default value included. A store of another system setting, a Wi-Fi join, a failed store or a restart SHALL NOT clear it.

#### Scenario: Host name stored from an open page after a loss
- **WHEN** the system record is unreadable, Network is open, a client without a token stores a host name and Nova restarts
- **THEN** the host name is in force, the voltage is 230000 mV and "system_config_unreadable" is still exposed

#### Scenario: Voltage stored after a loss
- **WHEN** "system_config_unreadable" is exposed and the installer stores a voltage of 230000 mV
- **THEN** the warning goes, and stays away after a restart

### Requirement: The choice of the open pages fails closed
The open pages SHALL be stored with the credentials, in the same write. An absent choice SHALL read as Schedule alone. A page that the image does not know, or that cannot be open, SHALL be ignored, without making the record unreadable. A factory reset SHALL restore the default.

#### Scenario: Page of a newer image
- **WHEN** the stored choice names a page that the image does not know
- **THEN** the password works, the known pages are open as stored, and no warning is exposed

#### Scenario: Power cut
- **WHEN** power is lost while the choice is stored
- **THEN** after the restart the old or the new choice applies, and the password works

#### Scenario: Page added by an update
- **WHEN** an update brings a page that can be open
- **THEN** it asks for the password until the installer opens it

#### Scenario: Reset cut short
- **WHEN** power is lost during a factory reset, before the credentials are erased
- **THEN** after the restart the password and the choice are as before, and no charge starts

#### Scenario: Reset completed
- **WHEN** a factory reset completes on a unit whose ten pages were open
- **THEN** only Schedule is open

### Requirement: LED settings are kept
The brightness (0 to 100 %, 40 by default), the rest brightness (0 to 100 %, 5 by default) and the rest delay (10 to 3600 s, 60 by default) SHALL be optional entries of the system record. With an unreadable record they SHALL read as the defaults. A change SHALL apply without a restart, once it is stored.

#### Scenario: Restart
- **WHEN** the brightness is set to 20 % and Nova restarts
- **THEN** it is 20 %

#### Scenario: Record of an earlier image
- **WHEN** Nova starts with a system record written before these settings existed
- **THEN** they have their defaults, and the Wi-Fi network and the other settings are as stored

#### Scenario: Power cut during the write
- **WHEN** power is lost while a new brightness is stored
- **THEN** after the restart the old or the new one applies, and the other settings of the record are unchanged

### Requirement: The display text is kept
Who writes the display SHALL be an optional entry of the system record: the controller by default, Nova in English, or Nova in French. Whether that display goes off at rest SHALL be another one, yes by default. An unreadable record or a value that the image does not know SHALL read as the controller, and an unknown value SHALL NOT make the record unreadable. A change SHALL apply without a restart, once it is stored.

#### Scenario: Restart
- **WHEN** French is chosen and Nova restarts
- **THEN** it is still French

#### Scenario: Language of a newer image
- **WHEN** the record holds a language that the image does not know
- **THEN** the controller writes its display, and the Wi-Fi network and the other settings are as stored

#### Scenario: Record unreadable
- **WHEN** the system record cannot be read at start
- **THEN** the display is left to the controller

#### Scenario: Screen that stays lit
- **WHEN** the installer chose that the screen stays lit and Nova restarts
- **THEN** it still stays lit; an older image that reads the record turns it off at rest

### Requirement: Access and badges are stored together
Nova SHALL store required access, remote start and up to 16 badges in one fixed RFID record. Each badge SHALL have a distinct number of 4, 7 or 10 bytes including leading zeros and a distinct nonblank name of 1 to 20 UTF-8 bytes without control characters. Changes SHALL apply only after a successful store. A tap for charging SHALL write no RFID record.

#### Scenario: Full list
- **WHEN** 16 badges with 10-byte numbers and 20-byte names are stored and Nova restarts
- **THEN** all remain usable and a seventeenth is refused

#### Scenario: Exact match
- **WHEN** a number shares its first 4 bytes with a stored 7-byte number but has only 4 bytes
- **THEN** it does not match that badge

#### Scenario: Failed removal
- **WHEN** storage fails while deleting a badge
- **THEN** the page reports failure and the original list stays in force

### Requirement: First use and damaged settings
An absent record SHALL mean both options off and an empty list. An unreadable record SHALL block access, disable remote start and report an error until the installer explicitly resets access. It SHALL NOT keep an image from being confirmed. Before image confirmation Nova SHALL refuse RFID changes and create no RFID item, even through another store or reset.

#### Scenario: Older installation
- **WHEN** a charger without an RFID record starts without a reader
- **THEN** charging is unchanged and no RFID warning is raised

#### Scenario: Corruption
- **WHEN** the newest RFID record fails its integrity check
- **THEN** no older list is used and access stays blocked until explicitly reset

#### Scenario: Trial boot
- **WHEN** a user stores Off on a trial image upgrading from a version without RFID and that image rolls back
- **THEN** the old image reads Off and finds no new RFID item

### Requirement: A reset with lost credentials erases the installer record last
In "recovery required", a factory reset SHALL follow the order of "Factory reset erases in a safe order", except that the installer record goes last, after the credentials. Until it is erased the unit SHALL stay in "recovery required" across restarts, and request no charge by itself once mode Off is stored. For this reset, this prevails over the "claimed" and "never recovery_required" of the scenarios on an interrupted reset or credentials erase.

#### Scenario: Power cut during the reset
- **WHEN** the credentials record is missing or damaged, and power is lost after any step of the reset
- **THEN** after restart either no record is left and the unit is unclaimed, or no PIN can be set and a new gesture completes the reset

### Requirement: Source choices survive upgrades
The source selection SHALL be a fixed part of each new measurement and vehicle record version, stored atomically with the corresponding topics. Earlier records SHALL select MQTT for nonempty topics and no source otherwise. A missing or unreadable record SHALL enable no HTTP input of its group. No settings rewrite SHALL occur on boot or confirmation alone.

#### Scenario: An existing installation
- **WHEN** a unit with all eight topics stored and four vehicle topics upgrades
- **THEN** all topics, units and options remain unchanged and no HTTP input is enabled

#### Scenario: Interrupted switch
- **WHEN** power fails during a change from a grid power topic to HTTP
- **THEN** on reboot the complete old or new selection applies, no previous reading survives and both sources can never be active together

#### Scenario: Damaged choices
- **WHEN** a stored measurement record encodes a topic and HTTP for one input, or unknown source bits
- **THEN** the record is unreadable, the MQTT configuration warning applies and required missing inputs trigger fallback

### Requirement: Token changes are stored before they count
A successful response to an issue or a revocation SHALL follow durable commit. A failed replacement with the old record intact SHALL preserve the previous authorization. A revocation SHALL refuse the token at once, even when its store fails. A store that cannot be read back SHALL be reported as failed. An unreadable verifier SHALL NOT block the mark of a new image, and the status SHALL then read not configured. A revocation without a stored record SHALL write nothing.

#### Scenario: Failed replacement
- **WHEN** the write of a new verifier fails and the old record is intact
- **THEN** the answer is an error without a secret, and the old token still works

#### Scenario: Revocation that cannot be stored
- **WHEN** the installer revokes the token while the storage is read-only
- **THEN** the answer is 503 `storage_error`, the token is refused at once and until the next restart, and the status still reads configured

#### Scenario: Store that cannot be read back
- **WHEN** the storage becomes read-only during the store of a new verifier
- **THEN** the answer is 503 `storage_error` without a secret, and no token is accepted until the next restart

#### Scenario: Update with a damaged verifier
- **WHEN** a new image starts with an unreadable verifier
- **THEN** the image is marked valid like any other, no report is accepted and the status reads not configured

### Requirement: The verifier has its own record
Only a verifier SHALL be persisted in a separate record. An absent, corrupt, regressed or unknown record SHALL disable input authorization without changing PIN access, unless the damage makes the whole storage unreadable (`config-storage`). No older secret SHALL regain access after a completed revocation or replacement, through a power cut or a single flipped bit.

#### Scenario: Damage after rotation
- **WHEN** the data of the current verifier, the last item written, becomes unreadable after replacement and an older one remains on flash
- **THEN** neither secret works and the installer can still log in

#### Scenario: Power loss at rotation
- **WHEN** power fails during replacement
- **THEN** only the previous or the new complete verifier can apply at boot, never both

#### Scenario: Unconfirmed image
- **WHEN** the running update has yet to be confirmed
- **THEN** source edits and token mutations are refused as `image_not_confirmed` and no new record kind, version or tombstone is introduced before possible rollback

### Requirement: The overrun signal is stored with the measurement sources
The topic of the overrun signal, its HTTP selection and the overrun delay SHALL be stored in the MQTT record, in a fixed part of a new version, so that the delay is never kept without the source. The defaults SHALL be no source and 15 s. The delay SHALL be 10 to 60 s, and the topic SHALL follow the rules of the measurement topics. A topic and the HTTP selection SHALL never both be set. A record without them SHALL read with the defaults, and the update SHALL write no record.

#### Scenario: Update of an existing unit
- **WHEN** a unit with eight measurement topics and connection settings stored is updated
- **THEN** every setting is unchanged, the overrun signal has no source, the delay is 15 s and no record is written

#### Scenario: Signal stored
- **WHEN** the installer stores a signal topic and a delay of 20 s, then Nova restarts
- **THEN** both are read back, and every other topic and connection setting is unchanged

#### Scenario: Signal never set
- **WHEN** the installer stores the measurements with no signal source and a delay of 15 s
- **THEN** the record keeps the format that it has without this input

#### Scenario: Power cut during the store
- **WHEN** power is lost while the signal topic is being stored
- **THEN** after the restart the old or the new settings are read whole

#### Scenario: Before the image mark
- **WHEN** a signal source is submitted before the running image is marked valid
- **THEN** it is refused as image not confirmed and nothing is stored

#### Scenario: Topic and HTTP both chosen
- **WHEN** the installer submits a signal topic and `grid_overrun` in the HTTP inputs, or a stored record holds both
- **THEN** the submission is refused naming `http_inputs` and nothing is stored, and the record is treated like any other MQTT record that breaks a rule

### Requirement: Settings that may be optional entries
Only these five settings close to a permission SHALL be entries: the list of open pages, whose loss closes all but Schedule; a comfort limit on a session, with whether it was reached; the random start window, whose loss starts a charge at the planned time; the manual start option, whose loss gives back the automatic start; the start given to a car, whose loss makes it wait.

#### Scenario: Start dropped by an older image
- **WHEN** an older image writes the user record during a started charge, and the new image is installed again
- **THEN** with the option on, the car waits for a new start

### Requirement: The manual start option is kept
The option of `manual-start` SHALL be an optional entry of the system record, off by default and with an unreadable record, kept across restarts and cleared by a factory reset.

#### Scenario: Record of an earlier image
- **WHEN** Nova starts with a system record written before this option existed
- **THEN** the option is off, the other settings are as stored, and nothing is written at start

### Requirement: The start of a charge is stored at once
Whether a car seen connected was started SHALL be an optional entry of the user record, "no" when absent. A change of it SHALL be stored at once, without the delay of a limit or the minimum time between changes of mode, and a planned restart SHALL wait for that write as for a change of mode. It SHALL never delay or prevent a change to mode Off. Nova SHALL write nothing for it while it does not change.

#### Scenario: Power cut after a start
- **WHEN** a start is accepted for a car seen connected and the power is cut 2000 ms later, with storage working
- **THEN** the stored record says that the car was started

#### Scenario: Restart right after a start
- **WHEN** a start is accepted with the minimum off time passed, and a planned restart follows 100 ms later
- **THEN** the restart waits for the write, and the charge goes on after it

#### Scenario: Start right after a change of mode
- **WHEN** mode Normal was stored 2000 ms ago and a start is accepted
- **THEN** the start is stored within 1000 ms, with storage working

#### Scenario: No car seen yet
- **WHEN** a start is accepted while the presence is unknown
- **THEN** nothing is written for it before a car is seen

#### Scenario: Write failure
- **WHEN** the write of a start fails
- **THEN** the charge goes on, the warning "settings not saved" is exposed, and the write is tried again at least every 1000 ms

#### Scenario: Off right after a start
- **WHEN** mode Off follows a start by 100 ms, with at least the 24 hot read cache lines available to storage
- **THEN** mode Off is stored within 1000 ms

#### Scenario: Unreadable user record
- **WHEN** the user record is unreadable at start
- **THEN** Nova is in mode Off and no start is in force
