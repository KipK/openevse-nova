# wall-clock Specification

## Purpose

Gives Nova a trusted wall-clock time from SNTP, used for absolute expiries such as temporary current limits, and defines when that time counts as set and which replies are refused.

## Requirements

### Requirement: Wall clock is unset until a valid sample
After every start the wall clock SHALL be unset until a valid SNTP sample is accepted. While it is unset, time-based features SHALL behave as charge-control specifies for a missing clock, and the clock status SHALL be reported as unset.

#### Scenario: Temporary limit before the first sync
- **WHEN** Nova has started, no SNTP reply was accepted, and the user requests a temporary limit
- **THEN** the request is refused with reason "clock not set" and the clock status is "unset"

#### Scenario: First valid reply
- **WHEN** a valid SNTP reply is accepted
- **THEN** the charger receives the wall-clock time and the clock status becomes "synced" with a sync age of 0 s

### Requirement: SNTP replies are authenticated by nonce and checked
Nova SHALL send a random 64-bit nonce as the request transmit timestamp and SHALL accept a reply only if it is at least 48 bytes, is in server mode, echoes the nonce as originate timestamp, has a non-zero transmit timestamp, stratum 1 to 15, no leap alarm, and arrives within 5000 ms.

#### Scenario: Spoofed reply
- **WHEN** a reply arrives whose originate timestamp differs from the nonce sent
- **THEN** it is ignored and the clock is unchanged

#### Scenario: Kiss-o'-death
- **WHEN** a reply with stratum 0 arrives
- **THEN** it is ignored and the next query waits at least 3600 s

#### Scenario: Unsynchronised server
- **WHEN** a reply has leap indicator 3
- **THEN** it is ignored

#### Scenario: Arbitrary datagram
- **WHEN** any byte sequence up to 1500 bytes is parsed as a reply
- **THEN** parsing returns accepted or refused without panic

### Requirement: Implausible times are refused
Nova SHALL refuse a time earlier than the firmware build time, which is never earlier than 2026-01-01T00:00:00Z, or more than 20 years after it. Times after the NTP era rollover of 2036-02-07 SHALL be decoded correctly.

#### Scenario: Time in 1970
- **WHEN** an otherwise valid reply carries a time before the build time
- **THEN** it is refused and counted as implausible

#### Scenario: After the 2036 rollover
- **WHEN** a valid reply carries the NTP seconds value for 2036-03-01T00:00:00Z (era 1)
- **THEN** the decoded time is 2087942400 s Unix time

### Requirement: Later samples update the clock without moving active expiries
Every later accepted sample SHALL update the wall clock. An active temporary limit SHALL keep the end time it had in monotonic time, so a clock step neither shortens nor extends it. A step of more than 60 s SHALL raise a "clock jump" warning.

#### Scenario: Clock steps forward during a temporary limit
- **WHEN** a temporary limit has 3600 s left and a new sample moves the clock 1800 s forward
- **THEN** the temporary limit still ends 3600 s after the step, and a "clock jump" warning is exposed

### Requirement: SNTP retry and refresh schedule
Nova SHALL query SNTP when the network comes up, retry after 30 s doubling up to 300 s until a sample is accepted, then refresh every 3600 s. An empty SNTP server setting SHALL disable queries.

#### Scenario: Server unreachable
- **WHEN** the network is up and the SNTP server never answers
- **THEN** queries are sent after 0, 30, 90, 210, 450 and then every 300 s, and the clock stays unset
