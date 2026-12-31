# published-updates Specification

## ADDED Requirements

### Requirement: Each version is published on one site
For each tag `vX.Y.Z` pushed on a clean commit, the project SHALL publish on its GitHub Pages site the release image of each supported chip at an address made of that version and that chip, then a file that names the latest version. A published image SHALL never be replaced by another one at the same address. The three latest versions SHALL stay available.

#### Scenario: New version
- **WHEN** the tag `v1.2.0` is pushed and the build reads its help from `v1.2.0`
- **THEN** the image of `v1.2.0` is on the site, and the latest version is `v1.2.0`

#### Scenario: Failed build
- **WHEN** the build of a tag fails, passes its size limit, or does not read its help from that tag
- **THEN** nothing is published and the latest version does not change

#### Scenario: Other tag
- **WHEN** the tag `v1.3.0-beta1` is pushed
- **THEN** the latest version does not change

### Requirement: Nova downloads only a published version of itself
A download request SHALL carry a version of the form `vX.Y.Z` and no address. Nova SHALL fetch the image from the project's site only, over a verified TLS connection, for its own chip. It SHALL refuse a redirection.

#### Scenario: Address in the request
- **WHEN** a request carries `https://example.org/a.bin` or `../v1.2.0` as its version
- **THEN** it is refused as an invalid field and no connection is opened

#### Scenario: Redirection
- **WHEN** the site answers with a redirection
- **THEN** the download fails, nothing is erased, and no other host is contacted

#### Scenario: False site
- **WHEN** the name of the site leads to a server without a valid certificate for it
- **THEN** the download fails with the reason `tls_certificate` and nothing is erased

### Requirement: The downloaded image is the one asked for
Before the first erase, Nova SHALL check that the image is Nova's, is made for its chip, carries the version asked for and fits the target slot. Every other check of an uploaded image SHALL apply. A downloaded image SHALL never be accepted as a foreign one.

#### Scenario: Another version at the address
- **WHEN** `v1.2.0` is asked for and the image received carries `v1.1.0`
- **THEN** the update ends with 422 `invalid_image` and the reason `version`, and no sector is erased

#### Scenario: Damaged image
- **WHEN** one byte of the image is changed on the way to the slot
- **THEN** the boot slot is not switched and the running version goes on

### Requirement: A download has the guards of an upload
A download SHALL apply the authorization, PIN, lockout, single update, confirmed image, charge, hold, pause, heap, MQTT, flash, restart and automatic return rules of an uploaded Nova image.

#### Scenario: Charge in progress
- **WHEN** a vehicle charges and an installer asks for a download with the PIN
- **THEN** the response is 409 `charge_in_progress`, no connection is opened, and the charge goes on

#### Scenario: Vehicle plugged in during the download
- **WHEN** a download runs with a proven hold and a vehicle is plugged in
- **THEN** the controller stays asleep and the download goes on

#### Scenario: Off during the download
- **WHEN** a user sets mode Off while a download is being written
- **THEN** the Off is stored within the bound of an update, and the new image starts with mode Off

#### Scenario: Upload at the same time
- **WHEN** a download runs and an image is uploaded
- **THEN** the upload gets 409 `update_in_progress` and the download goes on

#### Scenario: MQTT connected
- **WHEN** MQTT is connected and a download passes its PIN check
- **THEN** the MQTT session ends before the TLS connection opens, and comes back within 2000 ms if the download fails

### Requirement: The image is fetched by ranges of one sector
Nova SHALL ask for the image in ranges of at most 4096 B and SHALL accept only the range it asked for, with the total size of the first answer, uncompressed. It SHALL hold at most one sector of the image in RAM.

#### Scenario: Two event streams open
- **WHEN** two event streams are open, the pause is proven, and a download is asked for
- **THEN** it is admitted and completes

#### Scenario: Whole image in the answer
- **WHEN** the site ignores the range and answers 200 with the whole image
- **THEN** the download fails with the reason `http`, and nothing is erased

#### Scenario: Size changed
- **WHEN** the total size in a later answer differs from the first one
- **THEN** the update ends without a switch

### Requirement: A cut resumes, within bounds
After a lost connection Nova SHALL connect again and go on from the first sector it has not received. It SHALL wait at least 2 s before each new connection. The update SHALL end without a switch after 3 connections in a row that brought no sector, after 10 connections in all, or 300 s after its start. A connection that gives no whole record for 10 s SHALL count as lost. A reconnection SHALL take no buffer again.

#### Scenario: Short cut
- **WHEN** the connection is lost once at 600,000 B of a 1,500,000 B image and the site answers again
- **THEN** the download goes on from the same sector and completes

#### Scenario: Page opened during the download
- **WHEN** one more page is opened during the download, then the connection is lost once
- **THEN** the download goes on from the same sector and completes

#### Scenario: Site that closes after each answer
- **WHEN** the site closes the connection after each range of a 1,500,000 B image
- **THEN** Nova opens at most 10 connections, at least 2 s apart, and the update ends with 502 `download_failed` and the reason `tcp`

#### Scenario: Internet lost
- **WHEN** the connection is lost at 600,000 B and the site does not answer any more
- **THEN** the update ends within 300 s of its start with 502 `download_failed`, the hold is released, and the running version goes on

### Requirement: The download goes on without the page
Once admitted, a download SHALL go on to its end whether or not the client that asked for it is still connected, and the restart SHALL follow the switch.

#### Scenario: Phone turned off
- **WHEN** the client disappears at 30 % of the download
- **THEN** the download completes and Nova restarts with the new version

### Requirement: Nova never looks for updates by itself
Nova SHALL contact the site only for a download that a user asked for.

#### Scenario: Unit left alone
- **WHEN** Nova runs for 24 h and nobody asks for an update
- **THEN** it opens no connection to the site
