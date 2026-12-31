## ADDED Requirements

### Requirement: The page starts in the right language
The page SHALL use the language that this browser chose, else the browser's own language when Nova keeps it, else English. When it is not English, the page SHALL ask Nova for it before it shows a text, and SHALL start in English if it does not arrive within 3 s or is not an object of texts. A later start SHALL try again. A text of a pack SHALL be shown as text, never as HTML.

#### Scenario: Browser in Dutch
- **WHEN** Nova keeps `nl` and a browser in Dutch opens the page for the first time
- **THEN** the page is in Dutch, and no English text was shown before

#### Scenario: Language not kept
- **WHEN** a browser in Spanish opens the page and Nova does not keep `es`
- **THEN** the page is in English and works

#### Scenario: Language removed meanwhile
- **WHEN** this browser chose `de` and `de` was removed from another phone
- **THEN** the next start is in English, and Settings offers to add German

#### Scenario: HTML in a text
- **WHEN** a text of a pack holds `<b>`
- **THEN** the page shows these characters and creates no element

### Requirement: Languages are added from Settings
Settings SHALL list English, the languages kept, and the others as languages to add, each named in its own language. Choosing one to add SHALL say that the charger downloads it, show that it is in progress, then switch the page to it without a reload. A kept language SHALL be removable, English SHALL NOT. With three kept, the page SHALL ask which one to remove first. No password SHALL be asked for these actions.

#### Scenario: German added
- **WHEN** the user picks "Deutsch" and the charger stores it
- **THEN** the page changes to German, and the other browsers find it in their list

#### Scenario: Failure
- **WHEN** the download fails
- **THEN** the page stays in its language, says why in plain words, and offers to try again

#### Scenario: Pack of a former version
- **WHEN** a language kept is not of the version that runs
- **THEN** Settings offers to update it

### Requirement: The browser can bring a language to the charger
When the charger cannot download a language, the page SHALL offer to do it from this device. Only on that press SHALL it read the same pack from the project's site, without any credential, and send it to Nova with an installer session.

#### Scenario: Charger without Internet
- **WHEN** the charger answers `download_failed`, the user accepts and gives the installer password
- **THEN** the browser fetches the pack, Nova stores it and the page changes language

#### Scenario: Device without Internet
- **WHEN** the site cannot be reached from the browser either
- **THEN** the page says so, and nothing is sent to Nova

### Requirement: The setup offers the language of the phone
Once Nova has joined the home Wi-Fi, the last step of the setup SHALL offer to add the language of the browser when it is one of the ten and is not kept. The offer SHALL be written in that language and in English. The setup SHALL be complete without it.

#### Scenario: French phone
- **WHEN** a phone in French reaches the last step and accepts
- **THEN** the charger downloads French, although the phone has no Internet, and the page changes to French

#### Scenario: No Internet at home
- **WHEN** the download fails at the last step
- **THEN** the page says that a language can be added later from Settings, and the setup can be finished

### Requirement: Every language fits the screens
The Charge screen SHALL fit as required in each of the eleven languages. The other pages SHALL have no horizontal scrolling at 320 px in any of them.

#### Scenario: Longest texts
- **WHEN** the Charge screen is shown at 360×640 in German with every warning
- **THEN** nothing is cut and the page does not scroll

## MODIFIED Requirements

### Requirement: Every text comes from a locale file
Every user-visible text, including accessible names and placeholders, SHALL come from the English locale file or from the pack of the language in use. A missing key SHALL fall back to English, then to the key. The only texts outside them SHALL be the names of the languages and the offer of a language at the end of the setup, each written in its own language in the image.

#### Scenario: Literal text in a component
- **WHEN** a component contains a literal user-visible text
- **THEN** the UI lint fails

#### Scenario: Missing French key
- **WHEN** a key exists in the English file only and the UI runs in French
- **THEN** the English text is shown

### Requirement: The UI is served from the firmware image within its size budget
The page SHALL load at most two assets, served from the firmware image. The image MAY also hold small files that phones and browsers request on their own. All these files, gzipped as embedded, SHALL total at most 134,144 B. The page SHALL load nothing from another origin but a help text, the latest version or a language, on a press. At load it SHALL request only its two assets, the language in use when it is not English and the API calls of the data flow, and over `https://` the manifest and its icon.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI files totalling more than 134,144 B gzip
- **THEN** the UI check and the firmware build fail

#### Scenario: Design tokens add no asset
- **WHEN** the page is loaded in English over `http://`
- **THEN** it requests exactly two files, `index.html` and `app.js`, and the design tokens apply

#### Scenario: Unexpected file in the build
- **WHEN** the UI build writes a file other than `index.html`, `app.js`, `success.html`, `apple-touch-icon.png`, `icon-512.png` and `manifest.webmanifest`
- **THEN** the UI check fails

#### Scenario: Setup without internet
- **WHEN** a phone joined to the provisioning access point opens `http://192.168.4.1/`
- **THEN** the UI loads completely with no request to any other host

### Requirement: Screen text setting
The page Light and screen SHALL offer who writes on the charger's two-line screen: the charger itself, or Nova in one of the eight languages that this screen can show, whatever the language of the page. When Nova is chosen to write it, the page SHALL propose the page's language, or English when the page is in Chinese, Japanese or Korean, and SHALL say then that the screen cannot show these characters. It SHALL say, whatever the charger, that this takes a two-line screen and a controller of version 8.2 or later. A save SHALL NOT ask for a restart, and SHALL NOT store what was typed for the light. When Nova writes the screen, the page SHALL offer whether it goes off at rest, on by default.

#### Scenario: Nothing chosen yet
- **WHEN** the installer opens the page on a unit where nothing was chosen
- **THEN** the charger's own text is selected

#### Scenario: Turned on
- **WHEN** the installer chooses French and saves
- **THEN** the document sent is {"display_text": "fr", "off_at_rest": true} and the page does not ask for a restart

#### Scenario: Screen stays lit
- **WHEN** Nova writes the screen, the installer unticks "Turn the screen off at rest" and saves
- **THEN** the document sent has `off_at_rest` false; with the charger's own text this choice is not offered

#### Scenario: Page in German
- **WHEN** the page is in German and the installer chooses that Nova writes the screen
- **THEN** German is proposed

#### Scenario: Page in Japanese
- **WHEN** the page is in Japanese and the installer chooses that Nova writes the screen
- **THEN** English is proposed, Japanese is not in the list, and the page says why
