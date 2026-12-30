## MODIFIED Requirements

### Requirement: Controller variant detection
Nova SHALL derive the controller generation and build variant from the `GV` reply: three numbers separated by dots, then a suffix `.T2`, `.core`, `.legacy`, `.SAMD`, `.noWIFI`, `.EU` or none. Any other text after the three numbers SHALL be an unrecognised suffix, which keeps them. One leading `D` (development build) SHALL be ignored for this from generation 9 on, and kept in the version shown. Any other string SHALL decode as "unknown variant", without failing.

#### Scenario: EmonEVSE v8
- **WHEN** the reply to `GV` is `$OK 8.2.3.T2 5.2.1`
- **THEN** the variant is generation 8, suffix `.T2`

#### Scenario: UK/EU build v8
- **WHEN** the reply to `GV` is `$OK 8.2.3.EU 5.2.1`
- **THEN** the variant is generation 8, suffix `.EU`, tested, and its `$GE` flags are read as v8.2's

#### Scenario: Unrecognised suffix keeps the generation
- **WHEN** the reply to `GV` is `$OK 9.0.0.weird 5.2.1`
- **THEN** the variant is generation 9, minor 0, patch 0, with an unrecognised suffix, tested

#### Scenario: Unknown version string
- **WHEN** the reply to `GV` is `$OK 7.1.3 5.0.1`
- **THEN** the variant is generation 7, no suffix, flagged as untested

#### Scenario: Development build
- **WHEN** the reply to `GV` is `$OK D9.0.0.legacy 6.0.0`
- **THEN** the variant is generation 9, minor 0, patch 0, suffix `.legacy`, tested, and the version shown is `D9.0.0.legacy`

#### Scenario: Development build of generation 8
- **WHEN** the reply to `GV` is `$OK D8.5.0 5.2.1` and `$GE` reports bit 0x2000
- **THEN** it decodes as "unknown variant", the flags are read with the v9 table, and the disabled boot lock is reported

#### Scenario: Other prefix
- **WHEN** the reply to `GV` is `$OK X9.0.0 6.0.0`
- **THEN** it decodes as "unknown variant", without failing

#### Scenario: Other text after the numbers
- **WHEN** the reply to `GV` is `$OK 9.4.3.core.lcd 6.0.0` or `$OK 9.4.3-rc1 6.0.0`
- **THEN** the variant is generation 9, minor 4, patch 3, with an unrecognised suffix, tested
