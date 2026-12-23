# Spec Delta

## ADDED Requirements

### Requirement: A charge handed over by the clock needs sun at once
When a slot, the goal or a Boost ends during a charge and the sun decides from then on, the charge SHALL go on only if the needed readings are live and the latest ones are enough for 6 A. Otherwise the solar cap SHALL be 0 mA in the same control turn, without the hold. A charge that goes on SHALL follow every rule of a charge in mode Solar. A mode change by the user SHALL keep "Mode Solar always decides the charge it finds".

#### Scenario: Slot ends at night
- **WHEN** the sun option is on, a charge runs, and the slot ends at 06:00 with no surplus
- **THEN** the charge pauses at once, not after the hold

#### Scenario: Boost ends in full sun
- **WHEN** a Boost ends in mode Solar while the surplus allows 9 A
- **THEN** the charge goes on without a pause, at no more than the current it had

#### Scenario: No recent reading
- **WHEN** a slot ends during a charge and the grid power is not live
- **THEN** the solar cap is 0 mA and the charge pauses

### Requirement: The sun rules hold wherever the sun decides
Every requirement of `solar-divert` written for mode Solar SHALL hold in mode Scheduled outside the slots with the sun option, and none SHALL hold during a Boost or in a slot.

#### Scenario: Cloud outside the slots
- **WHEN** the mode is Scheduled, the sun decides, and a cloud takes the surplus during a charge
- **THEN** the charge holds at 6 A for the set time, then pauses, as in mode Solar
