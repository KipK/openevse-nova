## ADDED Requirements

### Requirement: A lost voltage stays visible until it is stored
When the stored system record is unreadable, Nova SHALL use the default voltage and expose the warning "system_config_unreadable" until the voltage is stored, the default value included. A store of another system setting, a Wi-Fi join, a failed store or a restart SHALL NOT clear it.

#### Scenario: Host name stored from an open page after a loss
- **WHEN** the system record is unreadable, Network is open, a client without a token stores a host name and Nova restarts
- **THEN** the host name is in force, the voltage is 230000 mV and "system_config_unreadable" is still exposed

#### Scenario: Voltage stored after a loss
- **WHEN** "system_config_unreadable" is exposed and the installer stores a voltage of 230000 mV
- **THEN** the warning goes, and stays away after a restart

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

### Requirement: Stored extra host names never cost the system settings
A stored system record that decodes but whose extra host names break the current rule SHALL stay readable with an empty extra host name list, and the warning "extra_host_names_dropped" SHALL be exposed until the extra host names are stored again, an empty list included. A store of another system setting, or a restart, SHALL NOT clear it. A system record that does not decode SHALL stay unreadable.

#### Scenario: Stored extra host name outside the rule
- **WHEN** a system record with a valid integrity check, a stored Wi-Fi network and the extra host names ["nova.lan", "localhost"] is loaded
- **THEN** the Wi-Fi, hostname, voltage and SNTP settings are restored, the extra host names are empty, and the warning "extra_host_names_dropped" is exposed

#### Scenario: Stored system record that does not decode
- **WHEN** a system record with a valid integrity check holds 5 extra host names
- **THEN** the record is unreadable and the system fail-safe values apply

#### Scenario: Another setting stored after names were dropped
- **WHEN** "extra_host_names_dropped" is exposed, the voltage is stored and Nova restarts
- **THEN** the warning is still exposed, and it goes once an empty list of extra host names is stored

### Requirement: Safety settings are never optional entries
An optional entry SHALL never carry, lower, or change the meaning of: Off, the installer maximum, the phase count, a load shedding limit, fallback or input (topic, unit, sign), a permission gate, or access. Two are not such settings and MAY be entries: the list of open pages, whose loss closes every page but Schedule, and a comfort limit on a session (time, energy, state of charge, range), with whether it was reached. An image SHALL find a record of a format version above its own unreadable.

#### Scenario: Installer record of a newer format
- **WHEN** an image reads an installer record of a format version above its own
- **THEN** the gate "installer configuration invalid" is closed, no charge starts, and a warning is exposed
