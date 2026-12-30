# web-ui Delta Specification

## ADDED Requirements

### Requirement: The Firmware page downloads the settings as a file
The Firmware page SHALL offer, with a session only and in English and French, a JSON file with the circuit (maximum current, phases, voltage), the permanent current limit, and the schedule, load shedding, solar, measurement, vehicle, wake, light and screen text settings, as last read from the charger. No file SHALL be made when one of them could not be read, when no circuit is set, or while the charger reports settings that it could not read.

#### Scenario: A read fails
- **WHEN** the vehicle settings cannot be read
- **THEN** no file is made and the page says that the settings could not be read

#### Scenario: Protected with every page open
- **WHEN** every page that can be open is open and a user without a session opens Firmware
- **THEN** the page asks for nothing by itself: a button asks for the login, and neither the download nor the restore is there before it

### Requirement: The settings file holds nothing private to the charger
The file SHALL carry no password, token, badge, access rule, network or broker setting, controller setting, live value, counter, history or mode.

#### Scenario: Settings downloaded
- **WHEN** the installer downloads the settings of a charger with a schedule, load shedding, a badge, an MQTT password and an input token
- **THEN** the file holds the schedule and the load shedding settings, and neither the badge, the password, the token nor any reading

### Requirement: A file is compared before anything is written
Once a file is chosen, the page SHALL read the settings of the charger again and list each page that would change, with the old and the new value of each field. It SHALL say when load shedding would be turned off. It SHALL treat the content of the file as text, keep no copy in the browser storage, and send nothing before the installer confirms. If the settings of the charger changed after the list was made, it SHALL show the new list and ask again.

#### Scenario: A source and load shedding change
- **WHEN** the file turns load shedding off and reads grid power over HTTP instead of MQTT
- **THEN** Load shedding and Measurements are listed with their fields, the page says that load shedding will be turned off, and nothing is sent

#### Scenario: Another installer saves meanwhile
- **WHEN** load shedding is turned on from another device after the list was made, and the file turns it off
- **THEN** the confirmation sends nothing and shows the list again, with load shedding turned off

#### Scenario: Nothing to change
- **WHEN** the file holds the settings of the charger
- **THEN** the page says that the charger already has them and offers no confirmation

#### Scenario: Only something outside the file changed
- **WHEN** the installer only changed the protected pages since the download
- **THEN** the page has said, beside the download, that the file does not hold them, and says that the charger already has the settings of the file

#### Scenario: Locked or left before confirming
- **WHEN** the installer locks or leaves the page before confirming
- **THEN** nothing is sent and the file is forgotten

### Requirement: A file that does not fit is refused before any write
The page SHALL refuse a file that is not a settings file of version 1, that names a section or a top-level field of a section unknown to the charger, or whose maximum current, phases or voltage are missing or differ from those of the charger. It SHALL say whether the circuit differs or the file cannot be restored on this charger. A section, or a field of a section, missing from the file SHALL keep the value of the charger.

#### Scenario: Other circuit
- **WHEN** a file of a 32000 mA circuit is chosen on a charger set to 16000 mA
- **THEN** the page says that the circuit differs, and nothing is sent

#### Scenario: Circuit missing
- **WHEN** the file has no circuit, or a circuit without its number of phases
- **THEN** it is refused and nothing is sent

#### Scenario: Later version or wrong file
- **WHEN** the file has `nova_settings` 2, holds a broker address, or is a picture
- **THEN** it is refused and nothing is sent

#### Scenario: File older than the firmware
- **WHEN** the file lacks a field that the firmware has gained since
- **THEN** that field keeps its value on the charger and the rest is compared

### Requirement: A restore writes in Off, one page at a time
The restore SHALL be possible only in mode Off. It SHALL send only the settings that differ, one request at a time, load shedding first when the file enables it and last otherwise, and SHALL never change the mode, the circuit, the network, the broker or the access rules. It SHALL stop at the first refusal, at a lost answer, when the last state received is not Off, and for good when the page is locked or left.

#### Scenario: Restore completed
- **WHEN** the installer confirms, in Off, a file that changes the schedule, the measurements and enables load shedding
- **THEN** load shedding is sent first, then the two others, nothing else, and the page says to check the measurements before choosing a mode

#### Scenario: Load shedding turned off last
- **WHEN** the installer confirms, in Off, a file that changes the measurements and turns load shedding off
- **THEN** the measurements are sent first, then load shedding
- **AND** a stop before load shedding leaves it on, with the refresh delay that it had

#### Scenario: Locked or left during the restore
- **WHEN** the page is locked or left while a section is being sent
- **THEN** no further section is sent, also after a new login, and choosing the file again lists what still differs

#### Scenario: Not in Off
- **WHEN** the charger is in mode Normal
- **THEN** the confirmation sends nothing, and the page asks to choose Off first

#### Scenario: Mode changed during the restore
- **WHEN** another device chooses Normal after the first section was sent
- **THEN** no further section is sent and the page says that the restore is not complete

### Requirement: An incomplete restore says where it stopped
After a stop, the page, when it is still shown, SHALL name the page whose settings were not confirmed, give the reason of the refusal or say that the answer was lost, and send nothing again by itself. Choosing the file again SHALL list only what still differs.

#### Scenario: Refused half-way
- **WHEN** the load shedding settings were stored and the measurements are refused because a topic is already a vehicle topic
- **THEN** the page names Measurements and the field, and the next comparison no longer lists load shedding

#### Scenario: Answer lost
- **WHEN** the connection drops before the answer to a section
- **THEN** the page says that the outcome is unknown and does not send it again
