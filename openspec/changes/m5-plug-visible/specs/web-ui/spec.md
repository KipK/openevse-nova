## MODIFIED Requirements

### Requirement: The binding constraint leads, the details list every cap
The banner SHALL show the binding constraint first and at most one item plus a count of others. The details view SHALL list every cap of `limits.caps` with its value, the closed gates, the chosen limit, the allowed maximum, the measured current, voltage and power, the session energy and the session charge time, each measurement with its age when stale.

#### Scenario: Cable limit below the user limit
- **WHEN** `binding` is `cable` at 13000 mA and the user limit is 16000 mA
- **THEN** the banner names the cable and the details list cable 13 A and user 16 A

## ADDED Requirements

### Requirement: The status block says whether the vehicle is plugged in
With a live state and a known vehicle presence, the status block SHALL say "Plugged in" or "Unplugged" in a badge, in every mode and status, except where its title already says it. An unknown presence SHALL show nothing.

#### Scenario: Vehicle shown in every state
- **WHEN** a charge runs, is paused, has reached its limit or is stopped by mode Off, with the vehicle connected
- **THEN** the status block says "Plugged in"

#### Scenario: Unknown presence
- **WHEN** `vehicle_connected` is null, or the controller link is down
- **THEN** there is no badge
