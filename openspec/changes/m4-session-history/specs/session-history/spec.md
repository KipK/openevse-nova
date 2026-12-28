## Purpose

Keep a bounded local list of completed charges without making control depend on storage.

## ADDED Requirements

### Requirement: Capture qualifying closes independently
Nova SHALL capture each observable meter close before replacement, retaining only sessions with at least 100000 mWh. Each row SHALL use whole Wh rounded down, meter charging seconds and UTC plug-in seconds or null if unknown at opening. Clock changes SHALL NOT reorder or redate rows. History SHALL report incomplete if boundaries cannot be recovered.

#### Scenario: Two closes in one save interval [L1, L2]
- **WHEN** sessions of 120 Wh and 130 Wh close 40 s apart and another plug-in occurs before the next allowed save
- **THEN** both rows are visible newest first and both persist once when storage catches up without changing meter save spacing

#### Scenario: Flapping plug [L1, L2]
- **WHEN** a single fresh absence is followed by presence, then confirmed closes of 0 mWh, 99999 mWh and 100000 mWh occur
- **THEN** only the last close adds a row, with 100 Wh

#### Scenario: Late clock sync and pause [L1, L2]
- **WHEN** an undated session charges 1800 s, pauses 600 s, gains clock sync and charges another 1200 s before closing above threshold
- **THEN** its date remains null and charging time is 3000 s

#### Scenario: Replacement in a snapshot [L1]
- **WHEN** a plug counter increment implies the close of a qualifying session and the new session is already closed in the same snapshot
- **THEN** both qualifying rows survive without counting energy twice

#### Scenario: No trustworthy boundary [L1]
- **WHEN** a stale snapshot, boot lock, pause, fault or unsynced reading occurs during a charge
- **THEN** it creates no row and the session stays open until the normal confirmed departure

#### Scenario: Several unseen plug-ins [L1]
- **WHEN** the plug counter advances by more than one between observations
- **THEN** only attributable values are used and the list is marked incomplete

### Requirement: Restore the meter boundary
History SHALL follow the saved open meter across restart, retain its known start, ignore downtime and reject duplicate closes of the same checkpoint. Import and reset SHALL preserve existing rows. Successful reset SHALL retain the open start but use only subsequent counters.

#### Scenario: Away during outage [L1, L2]
- **WHEN** a saved open session of 700 Wh and 900 s is restored and two fresh synced readings show absence
- **THEN** one row holds 700 Wh and 900 s, even after replay of that checkpoint

#### Scenario: Still present [L1, L2]
- **WHEN** a restored 700 Wh session remains connected and delivers another 300 Wh before confirmed unplug
- **THEN** one 1000 Wh row has the saved start

#### Scenario: Reset outcome [L1, L2]
- **WHEN** a 700 Wh open session undergoes a reset and gains 200 Wh before close
- **THEN** the row holds 200 Wh on success or 900 Wh on failure

#### Scenario: No retrospective dating [L1]
- **WHEN** the first connection is already present at boot without a saved start, then the clock synchronizes or an import succeeds
- **THEN** its eventual qualifying close has a null date and contains only the session's measured energy

#### Scenario: Reset and replug [L1]
- **WHEN** a reset staged at 700 Wh succeeds after the vehicle leaves at 750 Wh and a new session opens
- **THEN** the remaining 50 Wh do not qualify, earlier rows survive and the new session retains its own full counts

### Requirement: Recover bounded history independently
Nova SHALL keep the newest 50 qualifying sessions in close order and preserve committed rows through restart and compatible Nova OTA, subject to eviction and factory reset. A torn or damaged row SHALL be skipped without invalidating unrelated rows. Pending rows SHALL be distinguished from durable rows.

#### Scenario: Wrap and update [L1, L2]
- **WHEN** 51 rows commit and Nova updates
- **THEN** rows 51 through 2 appear in descending order

#### Scenario: Saved meter ahead of journal [L1]
- **WHEN** power fails after a meter checkpoint includes a close but before its summary is durable
- **THEN** no row is invented, the gap is reported and later closes cannot reuse its number

#### Scenario: Interrupted rotation [L1, L2]
- **WHEN** power fails during sector recycling or append
- **THEN** recovery shows the prior committed window or the window including the complete new row, never a partial row

#### Scenario: Bad checksum [L1, L2]
- **WHEN** one retained slot fails CRC
- **THEN** valid neighbors remain readable and history reports incomplete

#### Scenario: Scan deferred by a connected vehicle [L1, L2]
- **WHEN** a reboot with the vehicle present prevents safe reading and a qualifying session closes before recovery finishes
- **THEN** the list is marked incomplete until recovery, then the new row and previous entries appear in order without duplicates

#### Scenario: Journal ahead of restored meter [L1]
- **WHEN** a restored checkpoint covers 18 closes but its journal already contains number 19
- **THEN** Nova reports incomplete, quarantines the conflicting result and does not issue number 19 again

### Requirement: Control independence
History SHALL never delay or change charge, pause, Off, current limits, meter saves or restart. Nova SHALL defer unsafe flash operations, bound pending memory, and report degraded history on lost rows or storage failure.

#### Scenario: Busy or failed storage [L1, L2, L3]
- **WHEN** storage stalls, fails or lacks safe time while commands arrive
- **THEN** control outcomes and deadlines remain unchanged, pending work never blocks commands and loss is visible

### Requirement: Bound flash wear
A qualifying close SHALL produce at most one committed summary. Nova SHALL attempt at most one new append per 60 s and at most 32 per rolling 24 h of uptime. Excess qualifying closes SHALL stay pending within the 50-row window. Pages, clock updates, excluded sessions and time alone SHALL cause no journal writes or erases.

#### Scenario: Sustained qualifying closes [L1]
- **WHEN** a 33rd qualifying session closes after 32 append attempts in the last 24 h of this boot
- **THEN** it stays visible and pending until the rate limit and control conditions allow persistence

#### Scenario: No idle wear [L1, L2]
- **WHEN** the journal is up to date and a day passes with only page reads, clock syncs and sub-threshold closes
- **THEN** there are no history programs or erases

#### Scenario: History cannot keep up [L1]
- **WHEN** 51 qualifying rows await persistence without a safe write opportunity
- **THEN** only the latest 50 remain pending, history reports incomplete and charging continues
