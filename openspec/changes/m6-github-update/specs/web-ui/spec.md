## ADDED Requirements

### Requirement: The Firmware page finds the latest version on a press
The Firmware page SHALL offer to check for updates. Only on that press SHALL the page read the name of the latest version from the project's site, without any credential, and compare its three numbers with those of the version that runs. It SHALL say that Nova is up to date, or name the new version with a link to its notes and offer to install it. A build that is not a published version SHALL be offered the latest one.

#### Scenario: Nothing before the press
- **WHEN** the user opens the Firmware page and presses nothing
- **THEN** the browser sends no request to another host

#### Scenario: New version
- **WHEN** Nova runs `v1.9.0`, the latest version is `v1.10.0` and the user checks for updates
- **THEN** the page names `v1.10.0` and offers to install it

#### Scenario: Up to date
- **WHEN** the version that runs is the latest one
- **THEN** the page says so and offers no installation

#### Scenario: Older version on the site
- **WHEN** Nova runs `v1.2.0` and the site still names `v1.1.0`
- **THEN** the page says that Nova is up to date

#### Scenario: Site not reached
- **WHEN** the site does not answer within 10 s, or its answer is not a version
- **THEN** the page says that it cannot check for updates, and sending a file is still offered

### Requirement: The Firmware page installs the latest version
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

### Requirement: The UI is served from the firmware image within its size budget
The page SHALL load at most two assets, served from the firmware image. The image MAY also hold small files that phones and browsers request on their own. All these files, gzipped as embedded, SHALL total at most 134,144 B. It SHALL load nothing from another origin but a help text or the latest version, on a press. At load it SHALL request only its two assets and the API calls of the data flow, and over `https://` the manifest and its icon.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI files totalling more than 134,144 B gzip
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
