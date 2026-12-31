## MODIFIED Requirements

### Requirement: The display text is kept
Who writes the display SHALL be an optional entry of the system record: the controller by default, or Nova in English, French, Spanish, German, Czech, Dutch, Italian or Portuguese. The values stored by earlier images SHALL keep their meaning. Whether that display goes off at rest SHALL be another one, yes by default. An unreadable record or a value that the image does not know SHALL read as the controller, and an unknown value SHALL NOT make the record unreadable. A change SHALL apply without a restart, once it is stored.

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
