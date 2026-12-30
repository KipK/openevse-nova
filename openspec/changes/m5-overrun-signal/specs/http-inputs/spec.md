# Spec Delta

## ADDED Requirements

### Requirement: The overrun signal over HTTP
The measurements route SHALL accept `grid_overrun`: true for on, false for off, null for a signal that the sender lost. It SHALL follow the rules of the other members: its source must be HTTP, and a refused report changes nothing. A number or a text SHALL give 400 `invalid_body`.

#### Scenario: Signal with a reading
- **WHEN** a sender posts `{"grid_overrun":true,"grid_power_w":9400}` with both inputs configured for HTTP
- **THEN** the response is 200, the signal is on and both readings have the same receive time

#### Scenario: Text instead of a boolean
- **WHEN** a sender posts `{"grid_overrun":"on"}` or `{"grid_overrun":1}`
- **THEN** the response is 400 `invalid_body` and the signal is unchanged

#### Scenario: Refused field beside the signal
- **WHEN** a sender posts `{"grid_overrun":true,"grid_power_w":"high"}` with both inputs configured for HTTP
- **THEN** the response is 400 `invalid_body` and the signal is unchanged

#### Scenario: Signal over MQTT
- **WHEN** the overrun signal uses MQTT and a sender posts `{"grid_overrun":true}`
- **THEN** the response is 422 `invalid_field` naming `grid_overrun` and the signal is unchanged

## MODIFIED Requirements

### Requirement: Partial reports
Nova SHALL accept a nonempty JSON object on POST /api/v1/inputs/measurements or POST /api/v1/inputs/vehicle with the input token. Each allowed member takes a JSON number or null, and `grid_overrun` true, false or null. An omitted member SHALL keep its value, error and receive time. The 200 response `{"accepted":true}` confirms that the batch is in RAM. Control evaluates the latest readings on its own turn.

#### Scenario: An independent feed
- **WHEN** a sender posts `{"grid_power_w":-2300}` 12 s after a report of L1 current
- **THEN** the power is 2300 W exported and L1 is still 12 s old

#### Scenario: Two values in one report
- **WHEN** a sender posts `{"soc_pct":62,"range_km":285}` with both inputs configured for HTTP in km
- **THEN** the response is 200 and both readings have the same receive time
