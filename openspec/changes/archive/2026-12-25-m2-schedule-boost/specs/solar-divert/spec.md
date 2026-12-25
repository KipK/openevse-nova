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
Every requirement of `solar-divert` written for mode Solar SHALL hold in mode Scheduled while the sun decides, in a slot whose goal is reached included. None SHALL hold while it does not: during a Boost, or in a slot whose goal is not reached.

#### Scenario: Cloud outside the slots
- **WHEN** the mode is Scheduled, the sun decides, and a cloud takes the surplus during a charge
- **THEN** the charge holds at 6 A for the set time, then pauses, as in mode Solar

#### Scenario: Goal reached by the sun before the slot
- **WHEN** the sun gave the whole goal before noon, a slot starts at noon, and a cloud takes the surplus at 13:00
- **THEN** the charge does not change at noon, holds at 6 A for the set time from the cloud on, then pauses

## MODIFIED Requirements

### Requirement: Only Nova's own start command puts a start in progress
A start SHALL be in progress from the moment a `$FE` or `$SB` of Nova's own is sent, a console one and the unlocking of a sleeping controller excluded, until the first reading other than 0x00 after its reply, or after its time to answer, a controller reboot, another closed gate or a pause, and at most 15000 ms. A local wake, a console `$FE` or the end of a fault SHALL NOT raise the solar cap from 0 mA.

#### Scenario: Delay timer at night
- **WHEN** during a solar pause at night the controller wakes by itself, and 0x00 then 0x03 are read
- **THEN** the solar cap stays 0 mA in every turn, and `$FS` is sent as for any pause

#### Scenario: Console wake at night
- **WHEN** a console `$FE` wakes the controller during a solar pause at night
- **THEN** the solar cap stays 0 mA, and Nova pauses the controller again

#### Scenario: End of a fault at night
- **WHEN** the controller leaves a fault by itself at night in mode Solar, and 0x00 then 0x03 are read
- **THEN** the solar cap stays 0 mA in every turn

#### Scenario: Controller that stays in state 0x00
- **WHEN** Nova's `$SB` or `$FE` is answered, every later reading shows 0x00, and the surplus is lost 1 s after it
- **THEN** the solar cap is 0 mA at the latest 15000 ms after the command was sent, with any hold time

#### Scenario: Start command sent again
- **WHEN** Nova's `$FE` gets no reply and is sent again 2000 ms later, with no state read and no surplus
- **THEN** the 15000 ms count from the first of them

#### Scenario: Lock released at night
- **WHEN** Nova releases the boot lock of a controller that sleeps for lack of sun
- **THEN** no start is in progress, and the solar cap stays 0 mA in every turn

#### Scenario: Reply that never comes
- **WHEN** Nova's `$FE` gets no reply, 0x03 is read before its time to answer has passed, and what allowed the start ends
- **THEN** the start stays in progress until the next reading after that time, then `$FS` is sent
