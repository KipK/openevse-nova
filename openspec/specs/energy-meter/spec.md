# energy-meter Specification

## Purpose

Defines how Nova computes charging power, session energy, session charge time and total energy itself from the controller's current reading and the installation settings, when a session opens and closes, and how the meter survives restarts and is reset or seeded by the installer.

## Requirements

### Requirement: Power uses every phase of the charger
Nova SHALL compute the charging power in W as the effective grid voltage of `grid-measurement` times the current from the last `$GG` reading times the installer phase count (1 or 3). Nova SHALL assume that the vehicle draws on every phase of the charger and, in three-phase, the same current on each. The power SHALL have the age and staleness of the current reading it comes from, and SHALL be absent when that current is absent, negative or above 80000 mA.

#### Scenario: Three-phase charge
- **WHEN** the phase count is 3, the effective voltage the nominal 230000 mV and the last current reading 16000 mA
- **THEN** the power is 11040 W

#### Scenario: Single-phase charge
- **WHEN** the phase count is 1, the effective voltage the nominal 230000 mV and the last current reading 16000 mA
- **THEN** the power is 3680 W

#### Scenario: Measured voltage
- **WHEN** the phase count is 1, the effective voltage a measured 240000 mV and the last current reading 16000 mA
- **THEN** the power is 3840 W

#### Scenario: Stale current
- **WHEN** the last current reading is stale
- **THEN** the power is stale with the same age

### Requirement: Energy is integrated only from fresh charging readings
While a fresh status reading shows the controller charging (state 0x03), Nova SHALL add, for each `$GG` reading with a current from 0 to 80000 mA, the power of that reading times the time since the previous `$GG` reading, capped at 3000 ms, to the session energy and the total energy. Nothing SHALL be added while the link is not up, for a current outside that range, or for the part of a gap above 3000 ms.

#### Scenario: One hour at 16 A single-phase
- **WHEN** the controller charges for 3600 s at 16000 mA, with fresh readings every 1000 ms, single-phase at 230000 mV
- **THEN** the session energy and the total energy both rise by 3680 Wh, within 1 Wh

#### Scenario: Link lost for 60 s
- **WHEN** the link goes down for 60000 ms during a charge and comes back while the vehicle still charges
- **THEN** no energy is added for the 60000 ms gap and counting resumes with the first reading after the resync

#### Scenario: Current unavailable
- **WHEN** the controller charges and `$GG` reports a negative current
- **THEN** no energy is added for that reading

#### Scenario: Implausible current
- **WHEN** the controller charges and one `$GG` reading reports 2147483647 mA
- **THEN** no energy is added for that reading and the power is absent

#### Scenario: Paused
- **WHEN** the charge is paused and the controller reports state 0xFE
- **THEN** no energy is added

### Requirement: Nova counts the session charge time
Nova SHALL count the session charge time in s as the sum of the intervals between consecutive `$GG` readings, each capped at 3000 ms, during which a fresh status reading shows the controller charging. Nothing SHALL be counted while the link is not up or for the part of a gap above 3000 ms. A current outside 0 to 80000 mA SHALL NOT stop the time count.

#### Scenario: Charge with a pause
- **WHEN** a session charges for 1800 s, is paused for 600 s, then charges for 1200 s
- **THEN** the session charge time is 3000 s, within 5 s

### Requirement: A session opens at plug-in
When a fresh reading taken while the link is synced shows a vehicle connected and Nova last knew the vehicle not connected, Nova SHALL set the session energy and the session charge time to 0 and mark the session open. A pause, mode Off, a fault, a controller reboot or a Nova restart SHALL NOT reset the session.

#### Scenario: Plug-in after a previous session
- **WHEN** the last session closed at 12400 Wh and a vehicle is plugged in
- **THEN** the session energy is 0 Wh and the session is open

#### Scenario: Fault during a session
- **WHEN** a fault occurs after 5000 Wh and is cleared with the vehicle still plugged
- **THEN** the session energy continues from 5000 Wh

### Requirement: A session closes at unplug and stays visible
When two consecutive fresh status readings taken while the link is synced show no vehicle connected during an open session, Nova SHALL close the session, keep its energy and charge time unchanged until the next plug-in, and save the meter.

#### Scenario: Unplug
- **WHEN** the vehicle is unplugged after a 12400 Wh session and two status readings show no vehicle
- **THEN** the session is closed, the session energy still reads 12400 Wh, and the meter is saved

#### Scenario: Unplugged during a link loss
- **WHEN** the vehicle is unplugged while the link is down, and the link recovers
- **THEN** the session closes after the first two readings without a vehicle, and the meter is saved

#### Scenario: One reading without a vehicle
- **WHEN** a single status reading shows no vehicle between readings that show one
- **THEN** the session stays open

### Requirement: Readings around a controller reboot never close a session
Readings taken before the resync that follows a controller reboot or a link recovery has completed, and readings with state 0x00 or the boot-lock flag 0x4000, SHALL NOT open or close a session.

#### Scenario: Controller reboot with the vehicle plugged
- **WHEN** the controller reboots during a charge and resumes with the vehicle still plugged
- **THEN** the session stays open and its energy continues from its value before the reboot

#### Scenario: Boot-locked controller without the EV flag
- **WHEN** the resync's status reading shows state 0xFE, the boot-lock flag 0x4000 and no EV-connected flag while a vehicle is plugged
- **THEN** the reading neither opens nor closes a session

### Requirement: The meter is restored after a Nova restart
At start, Nova SHALL restore the total energy, the session energy, the session charge time and whether the session was open from the last saved meter. An open session SHALL continue while a vehicle is seen and SHALL close only after two readings without one, as at unplug. A closed session followed by a connected vehicle SHALL open a new session. Energy delivered while Nova was not running SHALL NOT be counted.

#### Scenario: Nova restarts during a charge
- **WHEN** Nova restarts 300 s after the last save during a charge and the vehicle is still plugged
- **THEN** the session continues from the saved session energy, without the energy of the last 300 s and of the restart

#### Scenario: Unplugged while Nova was down
- **WHEN** the saved session is open and the first two fresh readings after the restart show no vehicle
- **THEN** the session closes with the saved values and the meter is saved

#### Scenario: Power cut restarts Nova and the controller together
- **WHEN** after a power cut the first reading shows state 0xFE without the EV-connected flag and the next one shows the vehicle
- **THEN** the saved session continues

#### Scenario: Plugged in while Nova was down
- **WHEN** the saved session is closed and the first fresh reading after the restart shows a vehicle
- **THEN** a new session opens at 0 Wh

### Requirement: The meter is saved every 5 minutes while it changes
While its values changed since the last save, Nova SHALL save the meter 300 s after the last save attempt, at a session close, on a reset or an import, and once before a restart Nova initiates, after every user write. That last save SHALL NOT start during a factory reset, with read-only storage or with less than 5000 ms of the restart's limit left. A meter save SHALL be the lowest-priority configuration write and SHALL never delay a stored Off beyond the bounds of the `config` capability.

#### Scenario: Long charge
- **WHEN** a charge runs for 3600 s with the vehicle plugged before and after it
- **THEN** 11 to 13 periodic saves happen during it, besides any session close

#### Scenario: Power cut
- **WHEN** power is lost during a charge
- **THEN** after the restart the total energy is at least the value of the last save, at most 300 s of charging older than the cut

#### Scenario: Idle charger
- **WHEN** for 24 h no vehicle charges, whether one is plugged in or not, and no session opens or closes
- **THEN** no meter save happens

#### Scenario: Installer restart during a charge
- **WHEN** an installer restarts Nova 200 s after the last save during a charge, with no user write pending
- **THEN** one meter save is attempted before the restart, within the restart's bound

#### Scenario: Restart with slow storage
- **WHEN** an installer restarts Nova during a charge, with no user write pending, after a store that took 3300 ms
- **THEN** one meter save is attempted before the restart

#### Scenario: Restart with little time left for the meter
- **WHEN** a restart was asked and less than 5000 ms of its limit are left once the user writes are stored
- **THEN** no meter save is started for the restart, and the energy since the last save is lost

#### Scenario: Factory reset during a charge
- **WHEN** a factory reset runs while the meter has unsaved values
- **THEN** no meter save happens from the reset's start until the restart, and the energy record stays erased

#### Scenario: Off during a meter save
- **WHEN** mode Off is set while a meter save is in flight
- **THEN** the Off is stored within the bounds the `config` capability gives for an Off, and is written before any queued meter save

### Requirement: Session-close saves are spaced
A save triggered by a session close SHALL start at least 60 s after the last meter save attempt. A close sooner than that SHALL leave the meter to the next allowed save.

#### Scenario: Flapping vehicle
- **WHEN** a faulty pilot makes a session open and close every 3 s for 1 h
- **THEN** at most 72 meter saves happen in that hour, and the saved values trail the meter by at most 300 s of counting

### Requirement: The total energy never decreases
The total energy SHALL only increase, except through an installer reset or import, and except when a storage fault brings back an older save, which SHALL be shown by the `storage_read_only` warning. A failed save SHALL keep the running values and be retried 300 s after that attempt, or earlier at a session close.

#### Scenario: Failed save
- **WHEN** a periodic meter save fails during a charge
- **THEN** counting continues and the next attempt happens 300 s after the failed one, with the latest values

#### Scenario: Older save brought back
- **WHEN** a storage collection fault brings back the meter record saved before the latest one
- **THEN** the total reads that older value and the warning `storage_read_only` is exposed

### Requirement: An unreadable meter starts from zero with a warning
If no meter was saved, the meter SHALL start at 0 Wh with the session closed and an import allowed. If the saved meter is unreadable, Nova SHALL start the same way and expose the warning `energy_meter_unreadable` until a meter save succeeds.

#### Scenario: Damaged meter record
- **WHEN** the saved meter record fails its integrity check at start
- **THEN** the total energy is 0 Wh and the warning `energy_meter_unreadable` is exposed

### Requirement: Installer meter reset
An installer reset SHALL set the total energy, the session energy and the session charge time to 0, keep whether a session is open, and allow an import. It SHALL apply only after it is saved; a failed save SHALL leave the meter unchanged and be reported.

#### Scenario: Reset
- **WHEN** an installer resets a meter at 1235000 Wh after an import
- **THEN** the total energy is 0 Wh and an import is allowed again

#### Scenario: Reset not saved
- **WHEN** the save of a reset fails
- **THEN** the meter keeps its values and a storage error is reported

### Requirement: One import of the controller total
An import SHALL be allowed from the meter's first use and from each reset, until one import is done. It SHALL set the total energy to the controller's lifetime energy, read from `$GU` at that time, times the stored phase count, plus the open session's energy, which the controller has not yet added to its total. It SHALL apply only after it is saved.

#### Scenario: Three-phase import during a session
- **WHEN** the phase count is 3, the open session holds 2000 Wh, and the installer confirms a controller total of 400000 Wh that `$GU` still reports
- **THEN** the total energy becomes 1202000 Wh and a second import is refused until a reset

#### Scenario: Import after weeks of use
- **WHEN** the meter, never reset or imported, totals 80000 Wh single-phase with no open session and `$GU` reports 395000 Wh
- **THEN** the import sets the total energy to 395000 Wh, which already holds the energy Nova counted

### Requirement: An import is refused unless its inputs hold
An import SHALL be refused, changing nothing, when it is not allowed, when the link is not up, when the value the installer confirmed differs from the value `$GU` reports, or while a session is opening or closing.

#### Scenario: Controller total changed
- **WHEN** the installer confirmed 400000 Wh and `$GU` now reports 400500 Wh
- **THEN** the import is refused and the meter is unchanged

#### Scenario: Import while the vehicle is being unplugged
- **WHEN** an import is requested after one reading without a vehicle and before the session closed
- **THEN** it is refused and the meter is unchanged

#### Scenario: Link down
- **WHEN** an import is requested while the link is down
- **THEN** it is refused and the meter is unchanged

### Requirement: Energy uses the voltage in force at each reading
Nova SHALL integrate each counted `$GG` reading with the effective grid voltage in force when that reading is counted, so that a change of the effective voltage changes only the energy counted after it.

#### Scenario: Voltage changes during a charge
- **WHEN** a single-phase charge at 16000 mA runs 30 min at a nominal 230000 mV, then 30 min at a measured 240000 mV
- **THEN** the session energy grows by 1840 Wh then 1920 Wh, 3760 Wh in all (within 1 Wh)
