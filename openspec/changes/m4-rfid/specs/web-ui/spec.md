## ADDED Requirements

### Requirement: Badge settings on Access
Access SHALL show reader status, the two switches and the badge names with Add and Remove in English and French. Add SHALL guide the user through presenting, naming and saving or cancelling, and show the remaining time. Enabling remote start SHALL require confirmation that anyone on the local network can start without a badge, and that accepted MQTT commands can do so too.

#### Scenario: Confirm the scope
- **WHEN** the installer turns on remote start and dismisses the warning
- **THEN** the page sends no change

#### Scenario: Already enrolled
- **WHEN** the reader reports a known badge during Add
- **THEN** the page explains that it already exists and offers no duplicate save

#### Scenario: Broken reader
- **WHEN** the reader fails
- **THEN** Access shows the error and still offers to turn protection off

### Requirement: Charge explains access
Charge SHALL explain a badge wait, unknown badge or access error in both languages. While waiting with remote start enabled, a connected vehicle and a mode other than Off, it SHALL offer an explicit Resume without a badge, using the existing Resume action where available. It SHALL preserve the warning when Resume ends a reached limit and SHALL never submit automatically.

#### Scenario: Plain wait
- **WHEN** the car needs permission and remote start is off
- **THEN** Charge asks for a badge and offers no badge-free start

#### Scenario: Wait during a slot
- **WHEN** the car awaits permission in an active slot and remote start is enabled
- **THEN** the user can start it without changing mode or requesting Boost

#### Scenario: Reached limit
- **WHEN** Resume would both grant access and remove a reached limit
- **THEN** the action makes both consequences clear before the user presses it
