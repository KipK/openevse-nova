## RENAMED Requirements

- FROM: `### Requirement: Only an authorized upload ends the MQTT session`
- TO: `### Requirement: Only an authorized upload or an admitted language ends the MQTT session`

## MODIFIED Requirements

### Requirement: Only an authorized upload or an admitted language ends the MQTT session
An upload request refused before its step-up PIN matched, or refused because another upload runs, SHALL neither end nor resume the MQTT session. Nor SHALL a request to add a language that is refused at its admission, or because a charge runs.

#### Scenario: Upload with a wrong PIN
- **WHEN** MQTT is connected and an upload request carries a wrong step-up PIN
- **THEN** the upload is refused and the MQTT session stays connected

#### Scenario: Second upload during an upload
- **WHEN** an upload runs with MQTT yielded and a second upload request arrives
- **THEN** the second request is refused and MQTT stays `yielded` until the first upload ends

#### Scenario: Language during a charge
- **WHEN** MQTT is connected, a charge runs and a client asks for a language
- **THEN** the request is refused and the MQTT session stays connected

#### Scenario: Second language during a download
- **WHEN** a language is downloaded with MQTT yielded and a second one is asked for
- **THEN** the second request is refused and MQTT stays `yielded` until the first download ends
