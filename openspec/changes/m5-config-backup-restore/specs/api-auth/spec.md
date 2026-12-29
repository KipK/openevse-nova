# api-auth Delta Specification

## MODIFIED Requirements

### Requirement: Each route belongs to pages in one table
Except for the two input POSTs, every route that is not open to all SHALL name the pages that give access to it, and a write that stores a setting SHALL name one at most. The two input POSTs SHALL be classified separately as token-only in the same table. A read MAY name several when the pages show it. Except for the backup document, a resource SHALL NOT hold settings of a page that can be open together with settings of a page that cannot.

#### Scenario: Measurements opened alone
- **WHEN** only Measurements is open and a client without a token reads the shedding and the solar settings, then writes them
- **THEN** both reads answer 200 and both writes 401

#### Scenario: Restart from Network
- **WHEN** only Network is open and a client without a token posts to `installer/restart`
- **THEN** Nova restarts

#### Scenario: Host name and voltage
- **WHEN** Network is open and a client without a token puts a system document that carries `nominal_voltage_mv`
- **THEN** the response is 400 "invalid_body" and the voltage is unchanged

#### Scenario: Mixed settings cannot be opened
- **WHEN** every selectable page is open and the installer tries to make the backup route public
- **THEN** the backup route cannot be opened and no other route gains access to protected settings

## ADDED Requirements

### Requirement: Backup belongs only to Access
GET and PUT of `/api/v1/installer/backup` SHALL require a live installer session on Access on either interface, with the usual Host, Origin and PIN-state checks. Nova SHALL check authorization before parsing the file and again before committing to a restore. No rejected request SHALL expose settings or write records.

#### Scenario: Input token or absent session
- **WHEN** every selectable page is open and a claimed charger receives GET and malformed PUT with the HTTP input token or no token
- **THEN** each returns 401 `unauthorized` without disclosing any setting or field error

#### Scenario: Session lost before admission
- **WHEN** logout invalidates the session during file reception
- **THEN** the PUT fails with 401 before the first write
