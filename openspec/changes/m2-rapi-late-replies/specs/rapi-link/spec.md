## ADDED Requirements

### Requirement: A refusal during a resync is asked twice
After a first `$NK` with the matching sequence id to a resync `$GV`, `$GY`, `$SY`, `$GE`, `$GC` or `$GS`, Nova SHALL send no resync command for 1000 ms, then the same command with a new sequence id. The second such `$NK` to that step SHALL be its final answer. Only the end of the step, a new resync, a controller reboot or a link down SHALL forget the first one; a timeout, an unreadable reply or a `$NK` without sequence id SHALL NOT.

#### Scenario: Late refusal of the previous Nova
- **WHEN** Nova restarts while the controller boots, the controller then answers `$NK :07` to a `$SV` of the previous Nova, and the new Nova waits for the answer to its own `$GV :07`
- **THEN** `$GV :08` is sent 1000 ms later, its `$OK` continues the resync, and "unsupported controller" is not reported

#### Scenario: Burst of late refusals
- **WHEN** `$GV :07`, or `$GY :07`, is pending and `$NK :07`, `$NK :08` and `$NK :09` arrive one line at a time within 500 ms
- **THEN** the last two are dropped, the command is sent again with `:08` 1000 ms after the first, and its `$OK` continues the resync

#### Scenario: Refusals with something in between
- **WHEN** the resync `$GE` is answered `$NK` with its sequence id, then gets no reply, or an unreadable `$OK`, then `$NK` with its sequence id again
- **THEN** "unsupported controller" is reported

#### Scenario: Refused probe
- **WHEN** the link is down and the `$GV` probe is answered `$NK` with its sequence id
- **THEN** the link is reported syncing, and `$GV` is sent again 1000 ms later

#### Scenario: Reboot while the repeat waits
- **WHEN** `$AB` arrives 300 ms after a first refusal
- **THEN** it is handled at once, and a refusal in the resync that follows is a first one

## MODIFIED Requirements

### Requirement: NAK with sequence id is a final answer
A `$NK` carrying the matching sequence id SHALL complete the command as rejected and SHALL NOT be retried or counted toward link-down, except as "A refusal during a resync is asked twice" says. During resync a `$GY` or `$SY` finally rejected SHALL mark the heartbeat unavailable, a rejected `$SV` SHALL be skipped, and a `$GV`, `$GE`, `$GC` or `$GS` finally rejected SHALL report "unsupported controller".

#### Scenario: Controller without heartbeat supervision
- **WHEN** the resync `$GY` is answered `$NK :12`, and `$GY` sent again is answered `$NK :13`
- **THEN** "heartbeat unavailable" is reported, the resync continues with `$SV`, and the link is not reported down

#### Scenario: Controller with a voltmeter rejects SV
- **WHEN** the nominal voltage is 230000 mV and the resync `$SV 229999` is answered `$NK :14`
- **THEN** the resync continues with `$GE` and the voltage check for lost reboots is disabled

#### Scenario: Unsupported controller
- **WHEN** the resync `$GS` is answered `$NK :17`, and `$GS` sent again is answered `$NK :18`
- **THEN** "unsupported controller" is reported, no control command or pulse is sent, and the resync restarts only after an `$AB`
