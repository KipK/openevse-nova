# Spec Delta

## MODIFIED Requirements

### Requirement: Only Nova's own start command puts a start in progress
A start SHALL be in progress from the moment a `$FE` or `$SB` of Nova's own is sent, a console one and the unlocking of a sleeping controller excluded, until the first reading after its reply other than 0x00, a controller reboot, another closed gate or a pause, and at most 15000 ms. A local wake, a console `$FE` or the end of a fault SHALL NOT raise the solar cap from 0 mA.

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
