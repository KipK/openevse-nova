# load-shedding delta

## MODIFIED Requirements

### Requirement: A shedding pause resumes by Nova's resume rules
A pause caused by shedding SHALL end only when every needed input is live, the applied cap is at least 6000 mA, and Nova's resume dwell and minimum off time have passed. Exception: no cap is kept across a Nova restart, so after one, with the fallback `min`, the inputs need not be live: the fallback cap applies. Shedding alone SHALL cause at most one pause and resume per 30 s, and a load crossing the limit more often than every 30 s SHALL keep the charge paused.

#### Scenario: House load oscillating around the limit
- **WHEN** the house load alternates every 5 s between a load that gives a cap of 4000 mA and one that gives 10000 mA
- **THEN** after the first pause the charge stays paused while the alternation lasts

#### Scenario: Slow oscillation
- **WHEN** the house load alternates every 40 s between a load that gives a cap of 4000 mA and one that gives 10000 mA, for 10 minutes
- **THEN** no two resumes are less than 30 s apart

#### Scenario: Low load with periodic reports
- **WHEN** the refresh delay is 90 s, the default, the charge is paused, and the meter reports every 30 s
- **THEN** no fallback occurs over 30 minutes

#### Scenario: Restart with fallback min and no reading
- **WHEN** the fallback is `min`, Nova restarts during a shedding pause that it hands over to its next run, and no live or retained reading arrives
- **THEN** the shedding cap is 6000 mA, one `$FE` is sent no earlier than 30000 ms after Nova's start, and the charge stays at 6000 mA at most until every needed input is live

#### Scenario: Restart with fallback stop and no reading
- **WHEN** the fallback is `stop`, Nova restarts during a shedding pause that it hands over to its next run, and no reading arrives
- **THEN** the status is "paused by Nova" and no `$FE` is sent
