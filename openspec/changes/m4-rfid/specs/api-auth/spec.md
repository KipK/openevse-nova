## MODIFIED Requirements

### Requirement: Three pages always ask for the password
Access, Electrical installation and Safety SHALL never be open. Their routes SHALL need a live session whatever is stored: the installer limits, the nominal voltage, `installer/controller`, the extra host names, badge management and RFID policy, the choice of the open pages, the password change, the factory reset and the debug console commands.

#### Scenario: Every other page open
- **WHEN** all ten pages that can be open are and a client without a token reads or writes `installer/limits`, `installer/voltage`, `installer/controller` or `installer/host-names`, or writes `installer/access`
- **THEN** each response is 401 "unauthorized" and nothing changes

#### Scenario: Stored choice with unknown pages
- **WHEN** the stored choice has every bit set, those of no known page included
- **THEN** the ten pages are open and the routes of the three others still answer 401

#### Scenario: Access stays private
- **WHEN** a client without a session tries to list, enroll or remove badges, change either RFID setting or reset access, even with every selectable page open
- **THEN** a claimed unit answers 401 and nothing changes
