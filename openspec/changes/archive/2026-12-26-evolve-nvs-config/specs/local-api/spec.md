# Spec Delta

## MODIFIED Requirements

### Requirement: Installer limits carry the phase count
`GET /api/v1/installer/limits` SHALL return `phases` (1 or 3) and `phases_defaulted` (as the `config` capability defines it) with `max_current_ma`, and every PUT SHALL carry both values. A PUT without `phases` SHALL be refused with 400 "invalid_body". A PUT over an unreadable installer record before the image mark SHALL be refused with 409 "image_not_confirmed". Nothing is stored in either case.

#### Scenario: Read the limits
- **WHEN** an installer session reads the limits of a three-phase unit with a 32000 mA maximum
- **THEN** the answer holds `max_current_ma` 32000 and `phases` 3

#### Scenario: Three-phase before the image mark
- **WHEN** an installer session PUTs {"max_current_ma": 16000, "phases": 3} before the image mark, on a unit with a readable installer record
- **THEN** the response is 200, and 16000 mA and 3 phases are stored and applied

#### Scenario: Unreadable record before the image mark
- **WHEN** an installer session PUTs {"max_current_ma": 16000, "phases": 1} before the image mark, on a unit whose installer record is unreadable
- **THEN** the response is 409 "image_not_confirmed", and nothing is stored or queued

#### Scenario: Defaulted phase count
- **WHEN** the installer record is unreadable
- **THEN** the limits read `phases` 1 and `phases_defaulted` true

#### Scenario: PUT without a phase count on a commissioned unit
- **WHEN** an installer session PUTs {"max_current_ma": 16000} on a commissioned unit
- **THEN** the response is 400 with code "invalid_body" and the stored maximum and phase count are unchanged
