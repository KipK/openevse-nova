# Spec Delta

## MODIFIED Requirements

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
