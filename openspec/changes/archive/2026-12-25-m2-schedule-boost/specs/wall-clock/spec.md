# Spec Delta

## ADDED Requirements

### Requirement: Local time comes from a stored time zone
Nova SHALL store one time zone: a name for display, a UTC offset of -720 to 840 min, and optionally summer time, with its own offset, start and end. Start and end SHALL each be a month, a week of the month (1 to 4, or 5 for the last), a weekday and a minute of the local time in force before the change. Local time SHALL be worked out from UTC with it, without any network access. Without a stored zone there SHALL be no local time.

#### Scenario: Paris in winter and summer
- **WHEN** the zone is Paris and the UTC time is 2027-01-15 12:00, then 2027-07-15 12:00
- **THEN** the local time is 13:00, then 14:00

#### Scenario: Exact change
- **WHEN** the zone is Paris and the UTC time goes from 2027-03-28 00:59:59 to 01:00:00
- **THEN** the local time goes from 01:59:59 to 03:00:00

#### Scenario: Southern hemisphere
- **WHEN** summer time starts in October and ends in April, and the date is 15 January
- **THEN** summer time is in force

#### Scenario: Zone without summer time
- **WHEN** the zone has no summer time
- **THEN** the offset is the same all year

#### Scenario: Zone changed
- **WHEN** the zone is changed while the clock is set
- **THEN** the local time follows at once, without a new time sample, and no temporary limit moves

### Requirement: An invalid time zone is refused
A time zone with a value out of range, an unknown field, a summer time that starts and ends in the same month, or a summer offset equal to the normal one SHALL be refused, with nothing changed. The name SHALL be 1 to 40 printable ASCII characters and SHALL have no effect on the time.

#### Scenario: Thirteenth month
- **WHEN** a client sends a summer time that starts in month 13
- **THEN** it is refused and the stored zone is unchanged

## MODIFIED Requirements

### Requirement: Wall clock is unset until a valid sample
After every start the wall clock SHALL be unset until a valid SNTP sample is accepted. While it is unset, time-based features SHALL behave as charge-control and charge-schedule specify for a missing clock, and the clock status SHALL be reported as unset.

#### Scenario: Temporary limit before the first sync
- **WHEN** Nova has started, no SNTP reply was accepted, and the user requests a temporary limit
- **THEN** the request is refused with reason "clock not set" and the clock status is "unset"

#### Scenario: First valid reply
- **WHEN** a valid SNTP reply is accepted
- **THEN** the charger receives the wall-clock time and the clock status becomes "synced" with a sync age of 0 s
