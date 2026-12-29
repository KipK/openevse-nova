## MODIFIED Requirements

### Requirement: Unreadable or missing records fail safe
With an installer record present, a missing or unreadable user record SHALL yield mode Off, 6000 mA and no temporary limit. An unreadable installer record SHALL yield an installer maximum of 0 mA. None SHALL cause a resume, an `$SB` that ends a pause or a higher current. While the installer maximum is 0 mA, the clamped user limits SHALL NOT replace the stored ones.

#### Scenario: Unreadable user record
- **WHEN** the stored user record is unreadable and the installer maximum is 32000 mA
- **THEN** the charger starts in mode Off with a 6000 mA permanent limit and a warning is exposed

#### Scenario: Missing user record on a commissioned unit
- **WHEN** the installer record is present and no user record exists
- **THEN** the charger starts in mode Off with a 6000 mA permanent limit and a warning is exposed

#### Scenario: Unreadable installer record while charging
- **WHEN** Nova restarts during a charge and the installer record is unreadable
- **THEN** the charge is paused and the closed gate "installer configuration invalid" is reported

#### Scenario: Stored user limit kept while the installer record is unreadable
- **WHEN** the installer record is unreadable, the stored user limit is 16000 mA, and the user switches to mode Off
- **THEN** the user record stored afterwards is mode Off with 16000 mA, never the clamped 6000 mA
