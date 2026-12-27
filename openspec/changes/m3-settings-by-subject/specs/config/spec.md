## ADDED Requirements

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
- **WHEN** a factory reset completes on a unit whose nine pages were open
- **THEN** only Schedule is open

## MODIFIED Requirements

### Requirement: Safety settings are never optional entries
An optional entry SHALL never carry, lower, or change the meaning of: Off, the installer maximum, the phase count, a load shedding limit, fallback or input (topic, unit, sign), a permission gate, or access. Two are not such settings and MAY be entries: the list of open pages, whose loss closes every page but Schedule, and a comfort limit on a session (time, energy, state of charge, range), with whether it was reached. An image SHALL find a record of a format version above its own unreadable.

#### Scenario: Installer record of a newer format
- **WHEN** an image reads an installer record of a format version above its own
- **THEN** the gate "installer configuration invalid" is closed, no charge starts, and a warning is exposed
