## ADDED Requirements

### Requirement: The UI explains the firmware update hold and its refusal
The UI SHALL name the gate `firmware_update` as "Firmware update in progress" wherever closed gates are shown. On the firmware update page, it SHALL answer a 409 `charge_in_progress` with a message that the upload is refused while a charge runs and can be retried once the charge is paused or ended, and SHALL send nothing on its own.

#### Scenario: Upload refused during a charge
- **WHEN** the firmware update page posts an image and gets 409 `charge_in_progress`
- **THEN** the page shows that a charge is in progress, offers to retry, and does not retry by itself

#### Scenario: Second viewer during an update
- **WHEN** a second browser shows the Charge screen while another installer's upload holds the charger
- **THEN** the closed gate is shown as "Firmware update in progress"
