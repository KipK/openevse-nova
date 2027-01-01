## ADDED Requirements

### Requirement: The Firmware page names the online and the manual update
The Firmware page SHALL show the installation of a published version and the sending of a file as two titled parts, "Online update" then "Manual update", before the settings file and the restarts and factory reset. While an update runs, its progress SHALL take the place of both. A PIN that is needed SHALL be asked in the confirmation of either, refused there when its format is wrong, and cleared when the confirmation closes.

#### Scenario: Two updates told apart
- **WHEN** the installer opens the unlocked Firmware page
- **THEN** the two updates have their own titles, and no password field is on the page

#### Scenario: Wrong format
- **WHEN** the installer confirms an update of a protected page with a PIN of five characters
- **THEN** the confirmation says the format, stays open and nothing is sent

### Requirement: The user chooses a channel on the Firmware page
The Firmware page SHALL offer the channels stable, beta and development. It SHALL start on that of the version that runs: beta for `vX.Y.Z-beta.N`, stable for `vX.Y.Z`, development for any other build. The choice SHALL NOT be stored.

#### Scenario: Channel of the version that runs
- **WHEN** the page is opened on `v1.3.0-beta.2`, on `v1.2.0` and on `1a2b3c4-dirty`
- **THEN** the channel is beta, stable and development

#### Scenario: Channel changed after a check
- **WHEN** the user checked for updates, then chooses another channel
- **THEN** the page shows the version of that channel, without another request

### Requirement: The Firmware page finds the version of a channel on a press
The Firmware page SHALL offer to check for updates. Only on that press SHALL the page read the site's file, without any credential. It SHALL offer the version of the chosen channel, with a link to its notes, when it is not the one that runs, older or not. Otherwise, or when the channel has nothing, it SHALL say that the channel has no other version.

#### Scenario: Nothing before the press
- **WHEN** the user opens the Firmware page, chooses a channel and presses nothing else
- **THEN** the browser sends no request to another host

#### Scenario: New version
- **WHEN** Nova runs `v1.9.0`, stable names `v1.10.0` and the user checks for updates
- **THEN** the page names `v1.10.0` and offers to install it, without a warning

#### Scenario: Up to date
- **WHEN** the version that runs is that of the channel
- **THEN** the page says that there is no other version and offers no installation

#### Scenario: Channel without a version
- **WHEN** nothing stable is published yet and the user chooses stable
- **THEN** the page says that there is no other version

#### Scenario: Site not reached
- **WHEN** the site does not answer within 10 s, or its file holds a name that is not a version
- **THEN** the page says that it cannot check for updates, and sending a file is still offered

### Requirement: The Firmware page warns before a test or older version
Before the installation, the page SHALL say that a beta or a development version is a test version. Unless the versions offered and running both have a number and the one offered is higher, it SHALL say that the version may be older, and to check the limits and protections afterwards. A beta SHALL count as lower than the version it prepares. The help SHALL advise to download the settings file first.

#### Scenario: Stable chosen from a beta
- **WHEN** Nova runs `v1.3.0-beta.2` and stable is still `v1.2.0`
- **THEN** the page offers `v1.2.0` and says that it may be older, not that it is a test version

#### Scenario: Stable version after its beta
- **WHEN** Nova runs `v1.3.0-beta.10` and stable names `v1.3.0`
- **THEN** the page offers `v1.3.0` without a warning

#### Scenario: Next beta
- **WHEN** Nova runs `v1.3.0-beta.9` and beta names `v1.3.0-beta.10`
- **THEN** the page says that it is a test version, not that it may be older

#### Scenario: Development on either side
- **WHEN** Nova runs `1a2b3c4` and a version of any channel is offered, or Nova runs `v1.2.0` and `1a2b3c4` is offered
- **THEN** the page says that the version may be older

### Requirement: The Firmware page installs the version found
The installation SHALL start only after a confirmation, with the PIN unless the page is open, and SHALL send the version only. The page SHALL say that it can be closed, then show the restart and the version found, as for a file. A failure SHALL be told in plain words, with the offer to send a file.

#### Scenario: Installation
- **WHEN** the user confirms the installation of `v1.2.0`
- **THEN** the page shows a growing progress, then the restart, then that `v1.2.0` runs

#### Scenario: Charge in progress
- **WHEN** the charger answers 409 `charge_in_progress`
- **THEN** the page says to pause the charge first, and does not retry by itself

#### Scenario: Charger without Internet
- **WHEN** the charger answers 502 `download_failed` with the reason `dns`
- **THEN** the page says that the charger cannot reach GitHub and offers to send a file

#### Scenario: Version not there yet
- **WHEN** the charger answers 502 `download_failed` with the reason `not_published`
- **THEN** the page says to try again in ten minutes

### Requirement: The Firmware page follows any update from the state
While the gate `firmware_update` is closed, the Firmware page SHALL say that an update runs, whoever started it, with its progress once the state has one. A request that ends without an answer from Nova SHALL NOT be shown as a failure: the page SHALL say that the update succeeded when the version asked for runs, and that it did not complete only when it saw the gate closed, then open again without it.

#### Scenario: Page opened again
- **WHEN** the page is opened while a download is at 40 %
- **THEN** it shows that an update runs, with its progress

#### Scenario: Request lost before the first bytes
- **WHEN** the request is lost while the charger is still connecting, and `firmware_update` is null with the gate closed
- **THEN** the page says that the update runs

#### Scenario: Request lost before the charger got it
- **WHEN** the request is lost and the gate is not seen closed within 10 s
- **THEN** the page says that no update is running and offers to try again

#### Scenario: Reverse proxy that gives up
- **WHEN** a reverse proxy answers 504 after 60 s while the download goes on
- **THEN** the page goes on showing the progress and the result

#### Scenario: Update that ends without the page
- **WHEN** the request was lost, then the gate opens and the former version still runs
- **THEN** the page says that the update did not complete, and offers to send a file

## MODIFIED Requirements

### Requirement: Help and firmware have the same version
A firmware built from the clean commit of a version tag `vX.Y.Z` or `vX.Y.Z-beta.N` SHALL read the help text and link to the guide of that tag, the first form winning when a commit has both. Any other build SHALL use `main`. When the tag does not exist on GitHub, the UI SHALL show the failure text and SHALL NOT read `main` instead. A release build SHALL print which of the two its image reads, taken from the image itself.

#### Scenario: Published version
- **WHEN** Nova reports the build `v0.1.0` or `v0.1.0-beta.2`
- **THEN** the help text and the guide link are those of that tag

#### Scenario: Development build
- **WHEN** Nova reports the build `1a2b3c4`, `1a2b3c4-dirty`, `v0.1.0-dirty` or `v0.1.0-beta.2-dirty`
- **THEN** the help text and the guide link are those of `main`

#### Scenario: Tag not published
- **WHEN** Nova reports the build `v0.1.0` and GitHub answers 404 for that tag
- **THEN** the window shows the failure text and sends no request for `main`

#### Scenario: Tag added after a build
- **WHEN** a commit is built, then tagged `v0.1.0` (annotated or not), then built again as a release
- **THEN** the build prints `help: v0.1.0`, and the image reports the build `v0.1.0`

#### Scenario: Stable tag on the commit of a beta
- **WHEN** a release is built from a commit that has the tags `v0.1.0-beta.2` and `v0.1.0`
- **THEN** the image reports the build `v0.1.0`

#### Scenario: Release without its tag
- **WHEN** a release is built from a commit without a version tag, or that has only another tag, `v0.1.0-rc1` included
- **THEN** the build prints `help: main`

### Requirement: The UI is served from the firmware image within its size budget
The page SHALL load at most two assets, served from the firmware image. The image MAY also hold small files that phones and browsers request on their own. All these files, gzipped as embedded, SHALL total at most 134,656 B. It SHALL load nothing from another origin but a help text or the site's file of versions, on a press. At load it SHALL request only its two assets and the API calls of the data flow, and over `https://` the manifest and its icon.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI files totalling more than 134,656 B gzip
- **THEN** the UI check and the firmware build fail

#### Scenario: Design tokens add no asset
- **WHEN** the page is loaded over `http://`
- **THEN** it requests exactly two files, `index.html` and `app.js`, and the design tokens apply

#### Scenario: Unexpected file in the build
- **WHEN** the UI build writes a file other than `index.html`, `app.js`, `success.html`, `apple-touch-icon.png`, `icon-512.png` and `manifest.webmanifest`
- **THEN** the UI check fails

#### Scenario: Setup without internet
- **WHEN** a phone joined to the provisioning access point opens `http://192.168.4.1/`
- **THEN** the UI loads completely with no request to any other host
