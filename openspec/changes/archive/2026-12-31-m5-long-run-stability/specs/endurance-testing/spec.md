# Spec Delta

## Purpose

Define which workloads and measurements qualify as evidence of Nova's stability under repeated load and recovery.

## ADDED Requirements

### Requirement: Reproducible endurance results
The test suite SHALL report L1, L2 and L3 separately. A pass at one level SHALL require all its checks on the same revision, with the expected images, fixtures, clocks, durations and counts. A known violation SHALL fail the level. Missing evidence SHALL leave it incomplete. Reports SHALL exclude credentials, badge IDs and backup contents.

#### Scenario: Mixed revisions and short trials
- **WHEN** wear results come from another revision, the mixed run is shortened or a required test skips
- **THEN** the report identifies each missing full result and cannot pass L2

#### Scenario: A reset loses the final sample
- **WHEN** a reboot is detected during the continuous run and the last sample is missing
- **THEN** L2 fails with the last known time and the evidence of the reboot

#### Scenario: No hardware report
- **WHEN** all host and emulator checks pass without a human report
- **THEN** the report shows L1 and L2 passed and L3 pending

### Requirement: A week on the host clock
The L1 workload SHALL exercise seven consecutive virtual days on one charging core, with a scheduled slot, stale meter, recovery and unplug each day. It SHALL check each control turn against the slot, the active caps and the permission gates.

#### Scenario: The final daily cycle
- **WHEN** grid power stops in the seventh slot with fallback stop and later returns
- **THEN** the test requires a pause, a permitted recovery, a stop at slot end and seven complete daily cycles with no start outside a slot

### Requirement: Repeated interruptions during a charge
The manual L2 workload SHALL run for at least 3600 s of one ESP32-S3 guest boot, with six broker outages alternating with six HTTP meter gaps. Each cycle SHALL reopen a WebSocket and receive current state. The test SHALL check limits, fallback, recovery, heartbeat and resource use throughout the run.

#### Scenario: Only the broker stops
- **WHEN** the broker stops for 30 s with a live HTTP grid power feed as the only required measurement
- **THEN** the test requires uninterrupted charging, reconnection within 60 s of broker return and a new state publication after reconnection

#### Scenario: Only the required feed stops
- **WHEN** HTTP grid power stops for 90 s at a refresh delay of 60 s with fallback stop while MQTT remains connected
- **THEN** the test requires a 0 mA shedding cap and pause within 61000 ms of the last live report, no premature resume and charging again after live recovery and dwell before the cycle ends

#### Scenario: Free heap declines at every comparable checkpoint
- **WHEN** the six medians of settled free heap after the same interruption type decrease strictly
- **THEN** the report flags the series for investigation and withholds a pass even if the absolute floor holds

#### Scenario: One pulse missing without heartbeat expiry
- **WHEN** pulses are 20000 ms apart on a healthy link configured for a 30 s heartbeat
- **THEN** the test fails the 10000 ms cadence check with its one-poll-slot tolerance even if the relay reports no expiry

#### Scenario: Resource limits across reconnects
- **WHEN** any interval has a RAPI gap of at least 2000 ms, missed heartbeat, stuck turn, restart, heap low-water below 32768 B or main stack use above 24576 B
- **THEN** the test fails with the affected interval even if the final measurements are healthy

### Requirement: Manual load and storage checks
The L2 verdict SHALL include full isolation, pause, MQTT and HTTP input loads, flash churn, erase storm and wear with their existing assertions and layouts. CI and nightly workflows SHALL leave all long runs disabled.

#### Scenario: Wear under user writes
- **WHEN** the wear test stores 1000 user records
- **THEN** the report requires successful writes, observed collection, at most 8 erases, at most 18 flash calls per store and a worst measured interval below 1000 ms from observing the Off snapshot to storing it

#### Scenario: A workflow enables a soak
- **WHEN** a workflow sets a manual endurance switch
- **THEN** the CI guard fails without starting the soak

### Requirement: Hardware observation stays separate
Only an owner report SHALL qualify a 24 h observation of the classic ESP32 test charger without a vehicle, with MQTT enabled, a working reader and no planned reboot. The report SHALL record startup free heap after services connect, uptime, station and broker recovery and final reader status.

#### Scenario: Observation on the test charger
- **WHEN** the owner reports a full day including a station outage and a separate broker restart
- **THEN** a pass requires at least 73728 B free at startup, no restart, station recovery, MQTT reconnection within 60 s of the broker returning after its separate 30 s outage and a responding reader at the end
