## ADDED Requirements

### Requirement: LED settings are kept
The brightness (0 to 100 %, 40 by default), the rest brightness (0 to 100 %, 5 by default) and the rest delay (10 to 3600 s, 60 by default) SHALL be optional entries of the system record. With an unreadable record they SHALL read as the defaults. A change SHALL apply without a restart, once it is stored.

#### Scenario: Restart
- **WHEN** the brightness is set to 20 % and Nova restarts
- **THEN** it is 20 %

#### Scenario: Record of an earlier image
- **WHEN** Nova starts with a system record written before these settings existed
- **THEN** they have their defaults, and the Wi-Fi network and the other settings are as stored

#### Scenario: Power cut during the write
- **WHEN** power is lost while a new brightness is stored
- **THEN** after the restart the old or the new one applies, and the other settings of the record are unchanged

## MODIFIED Requirements

### Requirement: The choice of the open pages fails closed
The open pages SHALL be stored with the credentials, in the same write. An absent choice SHALL read as Schedule alone. A page that the image does not know, or that cannot be open, SHALL be ignored, without making the record unreadable. A factory reset SHALL restore the default.

#### Scenario: Page of a newer image
- **WHEN** the stored choice names a page that the image does not know
- **THEN** the password works, the known pages are open as stored, and no warning is exposed

#### Scenario: Power cut
- **WHEN** power is lost while the choice is stored
- **THEN** after the restart the old or the new choice applies, and the password works

#### Scenario: Page added by an update
- **WHEN** an update brings a page that can be open
- **THEN** it asks for the password until the installer opens it

#### Scenario: Reset cut short
- **WHEN** power is lost during a factory reset, before the credentials are erased
- **THEN** after the restart the password and the choice are as before, and no charge starts

#### Scenario: Reset completed
- **WHEN** a factory reset completes on a unit whose ten pages were open
- **THEN** only Schedule is open
