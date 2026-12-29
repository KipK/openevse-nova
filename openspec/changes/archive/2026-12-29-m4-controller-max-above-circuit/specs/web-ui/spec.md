## MODIFIED Requirements

### Requirement: The maximum currents are set with a slider
The maximum current of the circuit, the controller maximum and the hardware maximum SHALL be set with the usual slider, one position per ampere: the circuit from 6 A to the hardware maximum, the controller from 6 A to the lower of the installer maximum and the hardware maximum, the hardware from the installer maximum to 79 A. A stored value outside these bounds or between two amperes SHALL be shown as it is, but a controller maximum above them at the bound. Nothing SHALL be sent before Save.

#### Scenario: Circuit slider
- **WHEN** the hardware maximum is 32 A
- **THEN** the slider of the circuit ends at 32 A, on the page and in the setup

#### Scenario: Circuit slider without a hardware maximum
- **WHEN** the hardware maximum was never set
- **THEN** the slider of the circuit ends at 80 A, and at 24 A when the charger is at level 1

#### Scenario: Controller slider
- **WHEN** the installer maximum is 40 A and the hardware maximum 32 A
- **THEN** the slider of the controller maximum ends at 32 A

#### Scenario: Controller above its bound
- **WHEN** the controller maximum is 32 A and the installer maximum 16 A
- **THEN** the slider and its figure show 16 A, a notice as visible as the other warnings says that the controller is still at 32 A until Save, nothing is sent, and Save sends 16 A

#### Scenario: Hardware slider
- **WHEN** the hardware maximum was never set and the installer maximum is 32 A
- **THEN** its slider goes from 32 to 79 A, the page says that it was never set, and Save is disabled until the slider or a button was used

#### Scenario: First commissioning
- **WHEN** no installer maximum was ever stored
- **THEN** the slider of the circuit stands at 6 A, and nothing is sent before commissioning is confirmed

## ADDED Requirements

### Requirement: Electrical installation keeps Nova and the controller apart
Electrical installation SHALL group its settings under two headings, those of Nova first, then those of the controller, each with one sentence that says where they are kept.

#### Scenario: Nova and controller apart
- **WHEN** the installer opens Electrical installation
- **THEN** the maximum of the circuit, the nominal voltage and the restart of Nova are under Nova, and the controller maximum, the hardware maximum, the voltage level and the cable detection under the controller
