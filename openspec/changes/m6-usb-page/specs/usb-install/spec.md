## ADDED Requirements

### Requirement: A page installs Nova by USB

The project site SHALL offer a page that installs Nova over Web Serial, in English and French, loading nothing from
another origin and storing nothing in the browser. Without Web Serial it SHALL name the browsers that work and link to
the commands of the guide.

#### Scenario: A browser without Web Serial
- **WHEN** the page opens in such a browser
- **THEN** it names Chrome, Edge and Opera on a computer, links to the guide, and offers no button

#### Scenario: Only its own origin
- **WHEN** the page is used from start to end
- **THEN** no request leaves the site and the content security policy refuses nothing

### Requirement: Safety first

No connection SHALL be possible before the user has ticked that the board is out of the charger and that the adapter is
3.3 V. The page and that sentence SHALL name the board: OpenEVSE WiFi V1, no colour screen, no network socket.

#### Scenario: Box not ticked
- **WHEN** the box is not ticked
- **THEN** the connection button is disabled

### Requirement: Versions of the site

The page SHALL offer the channels that `latest.json` names, the most stable one first.

#### Scenario: No beta
- **WHEN** `latest.json` has no beta
- **THEN** no beta is offered and the stable version is selected

### Requirement: The board decides what may be written

The page SHALL read the chip, the flash size and the partition table, and SHALL write nothing to anything but a classic
ESP32 with 4 MB or 16 MB, and nothing when its major revision is below the one in the header of the application.

#### Scenario: A chip too old
- **WHEN** the application asks for v1.0 and the chip is v0
- **THEN** the page says that the chip is too old for Nova, and writes nothing

#### Scenario: Another flash size
- **WHEN** the board has 8 MB
- **THEN** the page says that only 4 MB and 16 MB are supported, and writes nothing

### Requirement: Checked downloads

Every file SHALL be downloaded and checked (SHA-256, kind of image, flash size and table of a head) before the board is
erased or written.

#### Scenario: A damaged file
- **WHEN** a file does not have the sum of `files.json`
- **THEN** the board is left as it was, still connected, and the choices can be taken again

### Requirement: Install from zero

After a confirmation, the page SHALL erase the whole flash, then write the application and last the head of the board's
flash size, each verified, so that the flash is the USB file of that version. A version without heads SHALL not offer it.

#### Scenario: 16 MB board
- **WHEN** a 16 MB board is installed from zero
- **THEN** its flash equals the 16 MB USB file of the version

### Requirement: Update and keep the settings

Only when the board holds one of the two partition tables of Nova exactly, and a bootloader, the page SHALL write the
application at 0x10000 and erase `otadata` only after the application is verified. It SHALL write nothing else.

#### Scenario: Unknown table
- **WHEN** the table differs by one entry
- **THEN** the update is disabled with its reason

#### Scenario: Cut while writing
- **WHEN** the cable is pulled out while the application is written
- **THEN** `otadata` and the settings are untouched, and the page says to connect again and update

### Requirement: Failures and log

After a failure the page SHALL say what state the board is in and what to do, and, where it has to connect again, to
put the board in installation mode first. It SHALL offer the raw log to copy,
without the MAC address.

#### Scenario: Log
- **WHEN** the loader prints the MAC address
- **THEN** the log of the page does not hold it
