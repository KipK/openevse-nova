## ADDED Requirements

### Requirement: Front button setting
Settings SHALL offer a front button switch. While Nova does not own the button, it SHALL say that this controller does not let Nova manage it, and offer no control, except to unlock a stored lock.

#### Scenario: Controller 9.0
- **WHEN** `button_owned` is false and the button is not locked
- **THEN** the setting is shown as unavailable with its reason

#### Scenario: Turned off
- **WHEN** the user turns the front button off
- **THEN** the page says that the charge can still be stopped from the web UI
