## ADDED Requirements

### Requirement: Controller restart
`POST /api/v1/installer/controller/restart` SHALL restart the controller and answer 200 once it reports its start, or 504 "outcome_unknown" after 20 s. A refusal SHALL be 409 with "charge_in_progress", "vehicle_connected", "stuck_relay", "controller_state_unknown", "link_not_ready" or "too_soon", or 503 "busy" while another installer command, a firmware update, a factory reset or a restart of Nova is under way, and nothing SHALL be sent. It SHALL belong to the Firmware page.

#### Scenario: Restart from a fault
- **WHEN** the controller reports a failed self-test, no vehicle is plugged in and the restart is asked
- **THEN** the controller restarts and the response is 200, also when the self-test fails again

#### Scenario: During a charge
- **WHEN** the restart is asked while the relay is on
- **THEN** the response is 409 "charge_in_progress" and the charge goes on

#### Scenario: Ventilation asked
- **WHEN** the restart is asked in state 0x04
- **THEN** the response is 409 "vehicle_connected" and nothing is sent

#### Scenario: No answer
- **WHEN** the controller does not report a start within 20 s
- **THEN** the response is 504 "outcome_unknown" and the restart is not sent again

#### Scenario: Setting asked meanwhile
- **WHEN** a controller setting is put while a restart waits for the start of the controller
- **THEN** the response is 503 "busy" and nothing is written

#### Scenario: Open and protected page
- **WHEN** a client without a token asks for the restart, first while Firmware is open, then while it is not
- **THEN** the first request is processed and the second gets 401

### Requirement: Nova does not restart while the controller restarts
While a restart of the controller waits for its start, the restart of Nova, the factory reset and the upload of a firmware SHALL answer 503 "busy", and Nova SHALL NOT restart, erase or write anything for them. The upload SHALL answer the same while any other installer command can still be answered.

#### Scenario: Both restarts
- **WHEN** the restart of the controller was sent 3 s ago, its start is not reported yet, and the restart of Nova is asked
- **THEN** the response is 503 "busy" and Nova goes on

#### Scenario: Update or factory reset meanwhile
- **WHEN** the restart of the controller was sent 3 s ago, its start is not reported yet, and a firmware upload or a factory reset is asked
- **THEN** the response is 503 "busy", nothing is erased or written, and the same request is accepted once the controller has started
