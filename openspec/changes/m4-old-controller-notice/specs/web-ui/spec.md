## ADDED Requirements

### Requirement: Charger status says that the controller is too old
When the controller reports a version older than 8.2.3, the warnings of Charger status SHALL say so with that version and the one needed, and a help text SHALL say what can go wrong. A version that cannot be read SHALL give no such warning. This warning SHALL NOT change what Nova does.

#### Scenario: Old controller
- **WHEN** the controller reports "7.1.3.EU" and Charger status is opened
- **THEN** the warnings say that the controller 7.1.3.EU is too old and that 8.2.3 or later is needed, with a "?"

#### Scenario: Recent or unreadable version
- **WHEN** the controller reports "8.2.3", "D9.0.0.legacy", "10.0.0" or a text that is no version, or no version is known yet
- **THEN** no such warning is shown
