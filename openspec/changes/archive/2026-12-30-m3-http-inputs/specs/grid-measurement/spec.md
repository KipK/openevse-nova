# grid-measurement Delta Specification

## RENAMED Requirements

- FROM: `### Requirement: Only the MQTT hand-off builds grid readings`
- TO: `### Requirement: Only the shared input hand-off builds grid readings`

## MODIFIED Requirements

### Requirement: Only the shared input hand-off builds grid readings
No code outside the shared MQTT and HTTP hand-off SHALL construct a grid reading or change its receive time or its retained mark, so that no consumer can make a reading look live or newer than it is.

#### Scenario: A consumer builds a reading
- **WHEN** a source file outside the shared MQTT and HTTP hand-off constructs a live or retained grid reading
- **THEN** the host test suite fails

#### Scenario: An HTTP reading
- **WHEN** a selected HTTP input receives a valid sample
- **THEN** only the shared interface constructs the live reading with Nova's receipt time and the same units as MQTT

### Requirement: A settings revision change resets every grid input
When a stored MQTT connection or measurement change advances the meter revision, every kept value, receive time and status of grid power, battery power, solar power, the grid currents and the dynamic power limit SHALL be dropped in the same control turn, and every power and current input SHALL be waiting.

#### Scenario: Topic changed during a charge
- **WHEN** grid power and L1 are live and the installer stores new MQTT settings
- **THEN** grid power and L1 are waiting in the next control turn, and no reading received before the store is used after it; only the shedding cap already in force stays, and it cannot rise

#### Scenario: Replacing the meter
- **WHEN** the installer replaces live grid power over MQTT with HTTP
- **THEN** readings from before the store cannot count towards recovery, even when a late MQTT packet arrives, and the first HTTP value alone cannot raise the cap

## ADDED Requirements

### Requirement: One validity policy for both transports
A live HTTP reading SHALL follow the same plausibility, freshness and recovery rules as a live MQTT reading of the same quantity. The refresh delay SHALL apply independently to power and phase current inputs. The last usable voltage and dynamic power limit SHALL retain their existing lifetime until replaced, a meter revision change or restart.

#### Scenario: Two readings after loss
- **WHEN** HTTP grid power resumes after staleness at 0 ms, 4999 ms and 5000 ms with a 60 s refresh delay and no L2 report
- **THEN** grid power is waiting through 4999 ms and live at 5000 ms, and L2 remains stale if it was stale

#### Scenario: Vehicle source changed
- **WHEN** only the vehicle source changes while a dynamic power limit is in force
- **THEN** the limit, meter values, their receive times and the meter revision are unchanged
