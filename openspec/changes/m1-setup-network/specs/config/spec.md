# Spec Delta

## MODIFIED Requirements

### Requirement: Installer, system and credential changes are stored before they apply
A change to installer, system or credential settings SHALL take effect only after its record was written successfully; a failed write SHALL leave running and stored settings unchanged and be reported. Exception: an installer maximum below the one currently applied SHALL apply even if its write fails, with a warning and retries of the latest accepted value at least every 1000 ms. System settings SHALL apply at the next restart, except the station network of a Wi-Fi join.

#### Scenario: Storage failure on an installer increase
- **WHEN** the installer maximum is 16000 mA, the installer submits 32000 mA and the write fails
- **THEN** the charger keeps 16000 mA and a storage error is reported

#### Scenario: Storage failure on an installer decrease
- **WHEN** the installer maximum is 32000 mA, the installer submits 16000 mA and the write fails
- **THEN** the charger applies 16000 mA at once, the warning "installer configuration not saved" is exposed, and the write is retried until it succeeds

#### Scenario: Retry superseded by a later change
- **WHEN** a 16000 mA decrease is applied unsaved and the installer then stores 20000 mA before a retry succeeds
- **THEN** the stored and applied maximum both end at 20000 mA

## ADDED Requirements

### Requirement: A Wi-Fi join stores the station network only after it joined
The station SHALL try the network of a Wi-Fi join before it is written. Nova SHALL adopt that network, without a restart, only once its `system` record is written. A failed join or a refused write SHALL leave the stored network unchanged and the station back on it.

#### Scenario: Wi-Fi join adopted without a restart
- **WHEN** the station joined the network of a Wi-Fi join and the `system` record with that network is written
- **THEN** that network is the stored network and the station stays on it, with no restart

#### Scenario: Wi-Fi join write refused
- **WHEN** the station joined the network of a Wi-Fi join and the write of the `system` record is refused
- **THEN** the stored network is unchanged and the station returns to it
