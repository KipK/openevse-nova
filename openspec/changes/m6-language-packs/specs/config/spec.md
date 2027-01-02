## MODIFIED Requirements

### Requirement: The display text is kept
Who writes the display SHALL be an optional entry of the system record: the controller by default, or Nova in English, French, Spanish, German, Czech, Dutch, Italian, Portuguese or Hungarian. Whether it goes off at rest SHALL be another one, yes by default. Values of earlier images SHALL keep their meaning. An unreadable record or an unknown value SHALL read as the controller, and that value SHALL NOT make the record unreadable. A stored change SHALL apply without a restart.

#### Scenario: Restart
- **WHEN** French is chosen and Nova restarts
- **THEN** it is still French

#### Scenario: Language of a newer image
- **WHEN** the record holds a language that the image does not know
- **THEN** the controller writes its display, and the Wi-Fi network and the other settings are as stored

#### Scenario: Record unreadable
- **WHEN** the system record cannot be read at start
- **THEN** the display is left to the controller

#### Scenario: Screen that stays lit
- **WHEN** the installer chose that the screen stays lit and Nova restarts
- **THEN** it still stays lit; an older image that reads the record turns it off at rest
