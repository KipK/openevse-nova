## MODIFIED Requirements

### Requirement: A solar pause follows Nova's pause and resume rules
A solar pause SHALL be a pause by Nova for a closed gate: resumed by itself after the 30 s dwell, handed over across a restart, and never ending a user pause by itself. A resume accepted while there is not enough sun SHALL turn it into a solar pause.

#### Scenario: Night
- **WHEN** the solar cap is 0 mA for 14 hours and the surplus is steady in the morning, with the vehicle plugged
- **THEN** exactly one `$FE` is sent, with no action of the user

#### Scenario: Restart in the night
- **WHEN** Nova restarts, by command or by its watchdog, during a solar pause, with the controller powered
- **THEN** the pause is still Nova's and charging starts by itself in the morning

#### Scenario: Stop at the charger in the night
- **WHEN** during a solar pause the controller is read awake by its own action, then asleep before any new `$FS` of Nova
- **THEN** the sun does not resume it, and the status says "paused by Nova (user pause)"

#### Scenario: Stop that Nova cannot see
- **WHEN** during a solar pause something stops the controller that is already asleep, with no other state read
- **THEN** the pause stays Nova's own, and the sun ends it

#### Scenario: Power cut during a user pause
- **WHEN** the user paused at 17:00 in mode Solar, and the power of Nova and the controller is cut and comes back at 03:00
- **THEN** no charge starts in the night, the status is a pause by Nova, and the car starts with the morning's steady surplus

#### Scenario: Power cut in mode Off
- **WHEN** the user chose Off at 17:00 and the power is cut and comes back at 03:00
- **THEN** the mode is still Off and the morning's surplus starts nothing

#### Scenario: Resume in the evening, sun in the morning
- **WHEN** the user paused at 17:00, resumes at 21:00 without sun, and the surplus is steady the next morning
- **THEN** exactly one `$FE` is sent in the morning
