## ADDED Requirements

### Requirement: A click outside closes a window
A click or a tap on the dimmed page around a window that can be left without an answer (charge limit, Boost, help, charge details, warnings, installation on an iPhone) SHALL close it as its Close button does: nothing is sent, and the focus returns to the control that opened it. A press that starts inside the window SHALL NOT close it, wherever it ends. Escape and Close SHALL keep working. The question before a firmware update and the full-screen console SHALL close only with their own controls.

#### Scenario: Click beside the Boost window
- **WHEN** the Boost window is open on a desktop and the user clicks the dimmed page
- **THEN** the window closes, no command is sent, and the Boost button has the focus

#### Scenario: Slider released outside
- **WHEN** the user drags the slider of the duration and releases the pointer outside the window
- **THEN** the window stays open with the value of the slider

#### Scenario: Click inside
- **WHEN** the user clicks an empty part of the window
- **THEN** the window stays open

## MODIFIED Requirements

### Requirement: The UI is served from the firmware image within its size budget
The page SHALL load at most two assets, served from the firmware image. The image MAY also hold small files that phones and browsers request on their own. The gzip sizes of all these files, as embedded, SHALL total at most 118,784 B. The UI SHALL load no resource from any other origin, except a help text that the user opens. At load it SHALL request only its two assets and the API calls of the data flow, and over `https://` the manifest and its icon.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI files totalling more than 118,784 B gzip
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
