# published-updates Specification

## ADDED Requirements

### Requirement: Each version has a release page
For each tag `vX.Y.Z` pushed on a commit of the main branch, the project SHALL build the release image of each supported chip and publish it on the version's release page. It SHALL publish nothing when the build fails, passes its size limit or does not read its help from that tag. The files of a published version SHALL never be replaced by others.

#### Scenario: New version
- **WHEN** the tag `v1.2.0` is pushed and the build reads its help from `v1.2.0`
- **THEN** the release page of `v1.2.0` holds the update file and the USB file

#### Scenario: Failed build
- **WHEN** the build of a tag fails, passes its size limit, or does not read its help from that tag
- **THEN** there is no release page for it, and the site does not change

#### Scenario: Tag outside the main branch
- **WHEN** the tag `v1.2.0` is pushed on a commit that the main branch does not hold
- **THEN** nothing is published

#### Scenario: Tag pushed again
- **WHEN** a tag whose release page exists is moved and pushed again
- **THEN** the workflow fails, and the files of that version stay the same

### Requirement: The site holds a copy of the releases
The project's GitHub Pages site SHALL hold the update files of the three highest versions among the published releases, drafts and prereleases left out, each at an address made of its version and chip, and a file that names the highest. Each file SHALL be the very one of the release page. The site SHALL be made again from the releases after each new one, and on request.

#### Scenario: Site after a release
- **WHEN** `v1.2.0` is released after `v1.1.0`
- **THEN** the latest version is `v1.2.0`, and its file on the site has the SHA-256 of the one on its release page

#### Scenario: Correction of an older version
- **WHEN** `v1.1.1` is released after `v1.2.0`
- **THEN** the latest version is still `v1.2.0`

#### Scenario: Version withdrawn
- **WHEN** the release `v1.2.0` is marked as a prerelease and the site is made again on request
- **THEN** the latest version is `v1.1.0`, and the file of `v1.2.0` is no longer on the site

### Requirement: Nova downloads only a published version of itself
A download request SHALL carry a version of the form `vX.Y.Z` and no address. Nova SHALL fetch the image from the project's site only, over a verified TLS connection, for its own chip. It SHALL refuse a redirection.

#### Scenario: Address in the request
- **WHEN** a request carries `https://example.org/a.bin` or `../v1.2.0` as its version
- **THEN** it is refused as an invalid field and no connection is opened

#### Scenario: Redirection
- **WHEN** the site answers with a redirection
- **THEN** the download fails with the reason `http`, nothing is erased, and no other host is contacted

#### Scenario: False site
- **WHEN** the name of the site leads to a server without a valid certificate for it
- **THEN** the download fails with the reason `tls_certificate` and nothing is erased

### Requirement: The downloaded image is the one asked for
Before the first erase, Nova SHALL check that the image is made for its chip, fits the target slot, names Nova as its project, and carries, after the `+` of its version, the version asked for. A wrong project or version SHALL be answered 422 `invalid_image` with the reason `version`. Every other check of an uploaded image SHALL apply. A downloaded image SHALL never be accepted as a foreign one.

#### Scenario: Version asked for
- **WHEN** `v1.2.0` is asked for and the image received carries `0.0.0+v1.2.0`
- **THEN** it is accepted

#### Scenario: Another version at the address
- **WHEN** `v1.2.0` is asked for and the image received carries `0.0.0+v1.1.0`
- **THEN** the update ends with 422 `invalid_image` and the reason `version`, and no sector is erased

#### Scenario: Image of another project
- **WHEN** the image received carries another project name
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
- **THEN** the Off is stored within 5000 ms, also while a connection opens, and the new image starts with mode Off

#### Scenario: Upload at the same time
- **WHEN** a download runs and an image is uploaded
- **THEN** the upload gets 409 `update_in_progress` and the download goes on

#### Scenario: Factory reset during a download
- **WHEN** a factory reset is accepted while a download runs
- **THEN** the download ends, the settings are erased, the boot slot is not switched, and the running version starts again

#### Scenario: Restart and Off during a reconnection
- **WHEN** a download waits to connect again, a user sets mode Off, then an installer asks for a restart
- **THEN** the download opens no connection any more, the Off is stored before the restart, and the running version starts in mode Off

#### Scenario: MQTT connected
- **WHEN** MQTT is connected and a download passes its PIN check
- **THEN** the MQTT session ends before the TLS connection opens, and a connection attempt starts within 2000 ms of a failed download if the station has an address

### Requirement: The image is fetched by ranges of one sector
Nova SHALL ask for the image in ranges of at most 4096 B and SHALL accept only the range it asked for, with the total size of the first answer, uncompressed. Any other answer SHALL end the update, 404 with the reason `not_published` and the others with `http`. Nova SHALL hold at most one sector of the image in RAM.

#### Scenario: Two event streams open
- **WHEN** two event streams are open, the pause is proven, and a download is asked for
- **THEN** it is admitted and completes

#### Scenario: Answer in pieces
- **WHEN** the site sends the headers alone in a record, then the range in three records
- **THEN** the range is accepted

#### Scenario: Last range
- **WHEN** 1,000 B of the image are left
- **THEN** Nova asks for these 1,000 B and accepts them

#### Scenario: Whole image in the answer
- **WHEN** the site ignores the range and answers 200 with the whole image, in records of 16,384 B
- **THEN** the download fails with the reason `http`, and nothing is erased

#### Scenario: Size changed
- **WHEN** the total size in a later answer differs from the first one
- **THEN** the update ends without a switch

### Requirement: A download that cannot start says so at once
A failure before the first range is received SHALL end the update without another try. A refused certificate and an answer other than the one expected SHALL never be tried again.

#### Scenario: Charger without Internet
- **WHEN** a download is asked for and the name of the site cannot be resolved
- **THEN** the response is 502 `download_failed` with the reason `dns` after one try, within 15 s of the end of MQTT's session, and nothing is erased

#### Scenario: Certificate refused at a reconnection
- **WHEN** the connection is lost at 600,000 B and the next server has no valid certificate for the site
- **THEN** the update ends at once with the reason `tls_certificate`, without a switch

### Requirement: A cut resumes, within bounds
After a connection lost past the first range, Nova SHALL connect again and go on from the first sector it has not received. Before each opening it SHALL wait at least 2 s, until the station has an address. The update SHALL end without a switch after 3 openings in a row without a sector, after 10 in all, or when bytes are missing 300 s after the download began. A connection without a whole record for 10 s SHALL count as lost.

#### Scenario: Short cut
- **WHEN** the connection is lost once at 600,000 B of a 1,500,000 B image and the site answers again
- **THEN** the download goes on from the same sector and completes

#### Scenario: Wi-Fi lost for a while
- **WHEN** the station loses its network for 40 s at 600,000 B, then has an address again
- **THEN** the download goes on from the same sector and completes

#### Scenario: Page opened during the download
- **WHEN** one more page is opened during the download, then the connection is lost once
- **THEN** the download goes on from the same sector and completes

#### Scenario: Site that closes after each answer
- **WHEN** the site closes the connection after each range of a 1,500,000 B image
- **THEN** Nova opens at most 10 connections, at least 2 s apart, and the update ends with 502 `download_failed` and the reason `tcp`

#### Scenario: Internet lost
- **WHEN** the connection is lost at 600,000 B and the site does not answer any more
- **THEN** the update ends within 300 s of its beginning with 502 `download_failed`, the hold is released, and the running version goes on

### Requirement: A download lets the user's changes be stored first
Nova SHALL open no connection while a change of the user is due or being stored. A change still not stored after 10 s SHALL end the update with `busy`.

#### Scenario: Setting that cannot be stored
- **WHEN** a mode change of the user cannot be written, and a download is asked for
- **THEN** the update ends with `busy` within 15 s of the end of MQTT's session, no connection is opened, and the hold is released

### Requirement: The download goes on without the page
Once admitted, a download SHALL go on to its end whether or not the client that asked for it is still connected, and the restart SHALL follow the switch. A restart or a factory reset asked meanwhile SHALL end it with `busy`, before any new connection or range.

#### Scenario: Phone turned off
- **WHEN** the client disappears at 30 % of the download
- **THEN** the download completes and Nova restarts with the new version

### Requirement: Nova never looks for updates by itself
Nova SHALL contact the site only for a download that a user asked for.

#### Scenario: Unit left alone
- **WHEN** Nova runs for 24 h and nobody asks for an update
- **THEN** it opens no connection to the site
