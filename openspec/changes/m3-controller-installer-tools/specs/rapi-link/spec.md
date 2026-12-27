## ADDED Requirements

### Requirement: Installer commands for the controller settings
The installer path of the link SHALL also carry `$SC <n>`, `$SC <n> M`, `$SL 1`, `$SL 2`, `$FF F 0`, `$SA <scale> <offset>`, `$S0 0`, `$S0 1` and `$FC`, and `$FF <letter> 1` for a safety check or the boot lock (`L`), under the same conditions as the cable detection. It SHALL carry neither `$FF <letter> 0` for another safety check, nor `$SL A`, `$FO`, `$SY 165`, `$Z0` or `$FF E`.

#### Scenario: Persistent maximum
- **WHEN** `$SC 32` is submitted with a live grant, without a vehicle, with a permitted current of 16 A
- **THEN** it is sent once, and the resync that follows sends `$SC 16 V`

#### Scenario: Vehicle plugged in just after a persistent maximum
- **WHEN** a vehicle is plugged in between the answer to `$SC 32` and the end of the resync
- **THEN** `$SC 16 V` is sent before any `$SB` or `$FE`

#### Scenario: Service level change is not a reboot
- **WHEN** `$SL 2` is answered and the next `$GG` reads the default voltage of the controller
- **THEN** no controller reboot is reported and `$SV` is sent again

#### Scenario: Forbidden command
- **WHEN** any sequence of installer commands is submitted
- **THEN** no frame body is `FF G 0`, `FF D 0`, `FF V 0`, `FF R 0`, `FF T 0`, `FF O 0`, `FF L 0`, `SL A`, `Z0`, or starts with `FO`

### Requirement: Calibration is read at sync
Nova SHALL read the current sensor calibration with `$GA` before it shows or changes it. A refused `$GA` SHALL make the calibration unavailable and SHALL NOT affect the sync or the charge.

#### Scenario: Refused
- **WHEN** the controller answers `$GA` with `$NK`
- **THEN** the link stays synced and the calibration is reported as unavailable
