## MODIFIED Requirements

### Requirement: Mode Solar always decides the charge it finds
Choosing mode Solar during a charge SHALL apply the surplus from the first control turn: lower current at once, hold, then pause, whoever started the charge. When the controller is read awake without a vehicle (state 0x01), there is no charge to hold: choosing mode Solar, or a change of settings that enters it again, SHALL set the solar cap to 0 mA until a steady surplus. A start of Nova's in progress SHALL go on, and a change of settings SHALL let the short charge of `vehicle-wake` go on.

#### Scenario: No sun
- **WHEN** a charge runs at 16 A in mode Normal, the grid imports 4000 W and the user chooses Solar
- **THEN** the current falls to 6 A within one control turn and charging pauses after the hold time

#### Scenario: Car plugged at night
- **WHEN** the mode is Solar, the short charge of `vehicle-wake` is off, there is no surplus and a vehicle is plugged in
- **THEN** no current is offered and no charge starts

#### Scenario: No vehicle yet
- **WHEN** the controller is awake without a vehicle in mode Normal, the user chooses Solar with no surplus or no live reading, and a vehicle is plugged in 30 s later
- **THEN** the solar cap is 0 mA from the first control turn, and the vehicle draws nothing until a steady surplus starts the charge

#### Scenario: Settings changed without a vehicle
- **WHEN** the sun started a charge without a vehicle, its hold runs, the installer changes the accepted grid power, and a vehicle is plugged in 30 s later without a surplus
- **THEN** the solar cap is 0 mA within one control turn of the change, and the vehicle draws nothing

#### Scenario: State 0x01 during a wake
- **WHEN** Nova's `$FE` was sent, a cloud comes, and 0x00, 0x01 then 0x03 are read
- **THEN** the solar cap is 6000 mA until the hold ends

#### Scenario: Enough sun
- **WHEN** a charge runs at 16 A in mode Normal, the grid exports 200 W and the user chooses Solar
- **THEN** the charge goes on without a pause, at 16 A or less
