## ADDED Requirements

### Requirement: A refusal during a resync is asked twice
A first `$NK` with the matching sequence id to a resync `$GV`, `$GY`, `$SY`, `$GE`, `$GC` or `$GS` SHALL make Nova send the same command once more with a new sequence id. Only a second `$NK` in a row to that step SHALL be its final answer. Two refusals of different steps, or of different resyncs, SHALL NOT add up.

#### Scenario: Late refusal of the previous Nova
- **WHEN** Nova restarts while the controller boots, the controller then answers `$NK :07` to a `$SV` of the previous Nova, and the new Nova waits for the answer to its own `$GV :07`
- **THEN** `$GV :08` is sent, its `$OK` continues the resync, and "unsupported controller" is not reported

#### Scenario: Late refusal on the heartbeat read
- **WHEN** the resync `$GY` is answered by one late `$NK` with its sequence id, and the next `$GY` by `$OK 30 6 0`
- **THEN** the heartbeat is marked available

### Requirement: An unsupported controller is checked again
While the controller is reported unsupported, Nova SHALL start a full resync 30000 ms after each report or failed check. The controller SHALL stay reported unsupported, without a second event, until a resync ends or the link goes down. No control command and no pulse SHALL be sent meanwhile.

#### Scenario: Wrong report ends by itself
- **WHEN** the controller was reported unsupported and answers every command from then on
- **THEN** the link is synced with a new generation at most 30000 ms later plus the time of a resync, with no `$AB` and no restart

#### Scenario: Controller that is really unsupported
- **WHEN** every `$GS` is refused for one hour
- **THEN** the link is reported unsupported during the whole hour, with one event, and no `$SC`, `$FS`, `$FE`, `$SB` or pulse is sent

#### Scenario: Controller gone during a check
- **WHEN** the link is unsupported and three attempts of a check in a row get no reply
- **THEN** the link is reported down, and the rules of a link that is down apply

## MODIFIED Requirements

### Requirement: NAK with sequence id is a final answer
A `$NK` carrying the matching sequence id SHALL complete the command as rejected and SHALL NOT be retried or counted toward link-down (exception: "A refusal during a resync is asked twice"). During resync a `$GY` or `$SY` rejected twice in a row SHALL mark the heartbeat unavailable, a rejected `$SV` SHALL be skipped, and a `$GV`, `$GE`, `$GC` or `$GS` rejected twice in a row SHALL report "unsupported controller".

#### Scenario: Controller without heartbeat supervision
- **WHEN** the resync `$GY` is answered `$NK :12`, then `$GY` again `$NK :13`
- **THEN** "heartbeat unavailable" is reported, the resync continues with `$SV`, and the link is not reported down

#### Scenario: Controller with a voltmeter rejects SV
- **WHEN** the nominal voltage is 230000 mV and the resync `$SV 229999` is answered `$NK :14`
- **THEN** the resync continues with `$GE` and the voltage check for lost reboots is disabled

#### Scenario: Unsupported controller
- **WHEN** the resync `$GS` is answered `$NK :17`, then `$GS` again `$NK :18`
- **THEN** "unsupported controller" is reported, no control command or pulse is sent, and the resync restarts after an `$AB` or 30000 ms later
