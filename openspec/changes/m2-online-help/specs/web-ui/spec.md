# Spec Delta

## ADDED Requirements

### Requirement: Help opens in a small window on request
The Measurements, MQTT and Load shedding sections SHALL offer a "?" button beside the settings that have a help text. Its accessible name SHALL name that setting. It SHALL open a window over the page with the help text, and closing the window SHALL return the focus to the button and leave the page, with its unsaved edits, as it was. The setup steps SHALL offer no "?" button. While a window of the UI is open, the page behind it SHALL NOT scroll.

#### Scenario: Help of a setting
- **WHEN** the user presses "?" beside Grid power with the UI in French
- **THEN** a window named after that setting shows the French text of that topic

#### Scenario: Keyboard only
- **WHEN** the user opens a help window with Enter, moves with Tab and closes it with Escape
- **THEN** the focus goes to the close button, stays inside the window, and returns to the same "?" button

#### Scenario: Unsaved edit kept
- **WHEN** the installer has typed a topic without saving, opens a help window, follows its guide link and comes back
- **THEN** the typed topic is still in its field

#### Scenario: Small phone
- **WHEN** a help window is open at 360x640 in French, in the light or the dark theme
- **THEN** nothing scrolls sideways, the close button is visible, every target is at least 44 px, and the accessibility check finds no fault

#### Scenario: Screen reader
- **WHEN** the help text arrives after the window has opened
- **THEN** it is announced, and it is marked as English when the English text replaces a missing translation

#### Scenario: Page behind the window
- **WHEN** a short help text is open on a phone and the user scrolls, over the window or over the dimmed page
- **THEN** the page behind does not move, and it scrolls again once the window is closed

### Requirement: A help text is read from the project on GitHub, on a click only
The UI SHALL read a help text only when the user opens it, directly from the project's repository on GitHub, and from no other host. Nova SHALL NOT receive or relay it, and the request SHALL carry no credential of the page. The window SHALL say, whatever the result, that the help comes from GitHub.

#### Scenario: Nothing before the click
- **WHEN** the user opens each section that has "?" buttons and presses none
- **THEN** the browser sends no request to another host

#### Scenario: One text for one click
- **WHEN** the user opens the help of one setting that exists in the language of the UI
- **THEN** the browser sends exactly one request to another host, for that text

#### Scenario: Installer session open
- **WHEN** the installer is logged in and opens a help window
- **THEN** the request to GitHub carries no `Authorization` header

#### Scenario: Window closed early
- **WHEN** the user closes the window before the text has arrived
- **THEN** the request is dropped, and a text that arrives later is shown nowhere

### Requirement: A help text cannot act on the page
The UI SHALL show a help text as text, with paragraphs, bold and lists only. It SHALL NOT create any other element, attribute, style, script or address from it. The only link SHALL lead to a guide of the project's own `docs/` directory, whatever the file contains, and SHALL open apart from the page.

#### Scenario: Code in a help text
- **WHEN** a help text contains an HTML image with a script handler, and a `javascript:` address
- **THEN** both show as plain characters, and nothing runs

#### Scenario: Guide link to another place
- **WHEN** the last line of a help text links to another site, or climbs out of `docs/`
- **THEN** the text is refused as unreadable, and no link is shown

### Requirement: A help that cannot be shown is said in plain words
When a help text does not arrive within 10 s, is longer than 4,096 characters, is missing in both languages, or is not a help text, the window SHALL say that the help is on the Internet and that this device could not get it. The page SHALL keep working, and a failure SHALL change neither the connection state shown nor the requests sent to Nova. Opening the window again SHALL try again.

#### Scenario: No Internet
- **WHEN** the user opens a help window on the setup access point, or on a network without Internet
- **THEN** the window says that the help is on the Internet and that this device could not get it, and the page still shows Nova as connected

#### Scenario: No answer
- **WHEN** GitHub accepts the request and sends nothing for 10 s
- **THEN** the request is dropped and the window says the same

#### Scenario: Login page instead of the help
- **WHEN** the network answers the request with an HTML page and status 200
- **THEN** the window says the same, and no part of that page is shown

#### Scenario: Endless answer
- **WHEN** the answer goes beyond 4,096 characters
- **THEN** the reading stops there and the window says the same

### Requirement: Help and firmware have the same version
A firmware built from the clean commit of a version tag `vX.Y.Z` SHALL read the help text and link to the guide of that tag. Any other build SHALL use `main`. When the tag does not exist on GitHub, the UI SHALL show the failure text and SHALL NOT read `main` instead. A release build SHALL print which of the two its image reads, taken from the image itself.

#### Scenario: Published version
- **WHEN** Nova reports the build `v0.1.0`
- **THEN** the help text and the guide link are those of the tag `v0.1.0`

#### Scenario: Development build
- **WHEN** Nova reports the build `1a2b3c4`, `1a2b3c4-dirty` or `v0.1.0-dirty`
- **THEN** the help text and the guide link are those of `main`

#### Scenario: Tag not published
- **WHEN** Nova reports the build `v0.1.0` and GitHub answers 404 for that tag
- **THEN** the window shows the failure text and sends no request for `main`

#### Scenario: Tag added after a build
- **WHEN** a commit is built, then tagged `v0.1.0` (annotated or not), then built again as a release
- **THEN** the build prints `help: v0.1.0`, and the image reports the build `v0.1.0`

#### Scenario: Release without its tag
- **WHEN** a release is built from a commit without a version tag, or that has only another tag
- **THEN** the build prints `help: main`

### Requirement: Every help topic exists in English and French
The project check SHALL fail when a "?" button has no English or no French text, when a topic has no button, when a text does not follow the format that the window shows or exceeds 1,500 characters, or when its guide link names a file or a section that does not exist. It SHALL also run when a change touches only `docs/`. A text missing in the language of the UI SHALL be replaced by the English one.

#### Scenario: French text missing
- **WHEN** a topic is added to the UI with its English file only
- **THEN** the check fails and names the missing file

#### Scenario: Guide section renamed
- **WHEN** a push changes only the heading of a guide section that a help text links to
- **THEN** the check runs and fails, naming the help file

#### Scenario: Format that the window cannot show
- **WHEN** a help file contains a table, a numbered list, code, HTML, a second link, `*italic*`, a list made with `*`, or a list that follows a sentence without an empty line
- **THEN** the check fails and names the file and the line

#### Scenario: Translated guide
- **WHEN** a French help text links to a section of a French guide whose heading has accents
- **THEN** the check accepts it, and the window links to that section

#### Scenario: Translation not written yet
- **WHEN** the UI runs in a language without the text of a topic
- **THEN** the window shows the English text

### Requirement: Each field keeps one short line
Each field of the Measurements, MQTT and Load shedding sections SHALL have at most one explanation line, of at most 90 characters, in English and in French. The line SHALL say what to know to type the right value without Internet; the rest SHALL be in the help. Live values, states, warnings before a save, refusals, notices and lost settings SHALL stay whole.

#### Scenario: Measurements without help
- **WHEN** the installer opens Measurements without Internet
- **THEN** grid power says W or VA and not kW, car included, positive when taken from the grid; each current says A, car included; the voltage says V, optional, what the charger receives, for example 230 or 240 and not 120 or 400

#### Scenario: Received limit without help
- **WHEN** the installer unfolds "Power limit received" without Internet
- **THEN** its line says that it is optional, that it takes a topic and not a number, and that the value is in W or VA and sent as a retained message, and "Use retained values" says to leave it off even with a received limit

#### Scenario: Load shedding without help
- **WHEN** the installer turns load shedding on without Internet
- **THEN** each limit has its example and says what it counts, the delay before a value is too old gives its example, the wait says to keep 60 because a shorter one can push the house over the limit, and the choice for a stopped meter says to pause if in doubt

#### Scenario: Save without help
- **WHEN** load shedding is on and the installer opens MQTT or Measurements without Internet
- **THEN** the whole warning is shown before the save

### Requirement: Power fields accept W or VA in words
The labels and lines of the fields that take a power SHALL say "W or VA" ("W ou VA" in French), never "W/VA". Displayed values SHALL stay in W. The help of these fields SHALL say that Nova counts 1 VA as 1 W, and why.

#### Scenario: Meter in VA
- **WHEN** the installer of a home whose meter gives VA opens Load shedding
- **THEN** the field is named "Power limit (W or VA)", and the power in use is shown in W

## MODIFIED Requirements

### Requirement: The UI is served from the firmware image within its size budget
The UI SHALL consist of at most two assets served from the firmware image, whose gzip sizes as embedded total at most 102,400 B. It SHALL load no resource from any other origin (no CDN, font or image), with one exception: a help text that the user opens. It SHALL issue no request at load other than its two assets and the API calls of the data flow.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI assets totalling more than 102,400 B gzip
- **THEN** the UI check and the firmware build fail

#### Scenario: Design tokens add no asset
- **WHEN** the UI is built
- **THEN** exactly two files are written, `index.html` and `app.js`, and the design tokens apply

#### Scenario: Setup without internet
- **WHEN** a phone joined to the provisioning access point opens `http://192.168.4.1/`
- **THEN** the UI loads completely with no request to any other host

### Requirement: One HTTP request at a time
The UI SHALL have at most one HTTP request to Nova in flight. Further requests SHALL wait in a queue, and a queued command SHALL be dropped, never sent, when commands are no longer allowed (connection lost, controller link down, Nova stalled). The reading of a help text does not go to Nova: it SHALL neither wait in this queue nor delay it.

#### Scenario: Two actions through the access point
- **WHEN** the user pauses while a re-read of an installer resource is in flight, with the stream open through the access point
- **THEN** the pause is sent after the re-read has ended, and the page never has more than two connections open

#### Scenario: Queued command after a connection loss
- **WHEN** a command waits in the queue and the stream is declared lost
- **THEN** the command is never sent and its control shows it was not sent

#### Scenario: Slow help text
- **WHEN** a help text has not arrived yet and the page refreshes its values from Nova
- **THEN** the request to Nova is sent at once

### Requirement: The installer configures measurements
The Measurements section SHALL offer one row per measurement, with its name, one short line on what to send, its topic and its latest value, and the option "Use retained values" below the rows. One save SHALL store them all. It SHALL ask for the PIN like the other installer pages without an installer session, and SHALL offer no choice of source while MQTT is the only one.

#### Scenario: Topic saved
- **WHEN** MQTT is on and the installer types a grid power topic and saves
- **THEN** one PUT carries every topic and "use retained values" as shown, and the page says that Nova reconnects

#### Scenario: Topic saved with MQTT off
- **WHEN** MQTT is off and the installer saves a topic
- **THEN** the page says that the topic is saved, and does not say that Nova reconnects

#### Scenario: Retained option saved
- **WHEN** the installer ticks "Use retained values" and saves
- **THEN** the PUT carries `use_retained` true

#### Scenario: Retained option kept
- **WHEN** "use retained values" is stored on and the installer changes a topic and saves without touching the checkbox
- **THEN** the PUT carries `use_retained` true

#### Scenario: Topic refused
- **WHEN** a PUT is answered 422 naming the L1 topic
- **THEN** the L1 row is visible and marked with the reason, and the other rows keep their input

#### Scenario: Refresh while typing
- **WHEN** the page refreshes its values while the installer types a topic
- **THEN** the typed topic is kept and no row moves

### Requirement: Each measurement row says what it is for
A row SHALL always say its unit, and the voltage and the received power limit that they are optional. It SHALL be marked as used by load shedding while a stored limit needs it. Its help SHALL say when it is needed and when to leave it empty.

#### Scenario: Grid power needed
- **WHEN** load shedding is on with a power limit
- **THEN** the grid power row is marked as used by load shedding

#### Scenario: Required and optional topics
- **WHEN** the installer opens Measurements with load shedding off
- **THEN** the voltage row says that it is optional, no row is marked as used by load shedding, and the help of grid power and of the currents says which limit needs them

#### Scenario: Power limit row
- **WHEN** the installer unfolds the other measurements
- **THEN** the row is named "Power limit received" and says that the value comes from a topic, so that nobody types a limit in it

#### Scenario: Voltage not set
- **WHEN** no voltage topic is stored
- **THEN** the voltage row says that it is optional, and its help says that Nova then uses the voltage set by the installer

### Requirement: The voltage row names both of its uses
The voltage row SHALL say to send the voltage that the charger receives, with the usual values in Europe and in the US (230 V and 240 V) and the two usual mistakes (120 V and 400 V). Its help SHALL say that it is the voltage of one phase, which value belongs to which region, and that the energy count and the power limit of load shedding both use it.

#### Scenario: Voltage used by the power limit
- **WHEN** load shedding is on with a power limit of 9000 W and the installer opens Measurements
- **THEN** the voltage row says not to send 120 V, because with the house at 3000 W the car may take 26 A at 230 V but 50 A if the topic sends 120 V

### Requirement: The received power limit row says when it applies
The row "Power limit received" SHALL say that the value must be sent retained. Its help SHALL say that it can only lower the power limit of load shedding, that a save or a restart forgets it, and that the limit of the Load shedding section applies until a value arrives.

#### Scenario: Limit forgotten by a save
- **WHEN** a limit of 4000 W was received live, the configured limit is 9000 W, and the installer saves either section
- **THEN** the row says that nothing arrived yet, until the limit is received again, and its help says that the power limit of Load shedding applies meanwhile

#### Scenario: Retained limit with the option off
- **WHEN** "use retained values" is off and the broker holds a retained power limit
- **THEN** the row shows that limit after the save, marked as retained

### Requirement: Grid power is shown with its direction
The grid power row SHALL say in words whether the house takes power from the grid or sends power to it, with the power as a positive number in W. Its line SHALL say that a positive value is taken from the grid, and that the unit is not kW. Its help SHALL say how to correct a reversed sign and a value in kW.

#### Scenario: Import
- **WHEN** the grid power reading is 1240000 mW
- **THEN** the row says that the house takes 1240 W from the grid

#### Scenario: Export
- **WHEN** the grid power reading is -800000 mW
- **THEN** the row says that the house sends 800 W to the grid, with no minus sign

#### Scenario: Zero
- **WHEN** the grid power reading is 0
- **THEN** the row shows 0 W with no direction

#### Scenario: Meter that sends kW
- **WHEN** the topic receives 1.24 for a house that takes 1240 W
- **THEN** the row says that the house takes about 1 W, and its line says that the value must not be in kW

### Requirement: The installer configures load shedding
While load shedding is on, the Load shedding section SHALL offer the installer the shedding settings, each with one short line, with an example where it helps to type the value, and SHALL ask for the PIN like the other installer pages without an installer session. It SHALL say which measurement a limit needs when it is missing.

#### Scenario: Power limit without a power topic
- **WHEN** a power limit is set and no grid power topic is configured
- **THEN** the page says that the power limit needs the grid power, with a link to Measurements once the limit is saved

#### Scenario: Current limit on one phase
- **WHEN** the installer phase count is 1
- **THEN** the line of the current limit says that it is for a meter that gives only amps, and on three phases that it counts the car, each with the main breaker as its example

#### Scenario: Refused by validation
- **WHEN** a PUT is answered 422 naming `refresh_delay_s`
- **THEN** the refresh delay field is marked with the reason and the other fields keep their input
