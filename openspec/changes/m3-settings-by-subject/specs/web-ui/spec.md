## ADDED Requirements

### Requirement: A page asks for the password only while it is protected
A settings page SHALL show the login in its place when it is not open and there is no session, and its content otherwise. It SHALL be the same through the access point. A 401 on an open page SHALL show the login. In the list, a padlock with a text for screen readers SHALL mark the pages that ask. Where another requirement says that a section asks for the PIN, it does so only while protected.

#### Scenario: Open page
- **WHEN** Solar is open and a user without a session opens it
- **THEN** the solar settings are shown, no password is asked, and a save works

#### Scenario: Open page beside protected ones
- **WHEN** only Load shedding is open and a user without a session opens it
- **THEN** it names the measurement that is missing, as with a session, and no request gets 401

#### Scenario: Closed from another device
- **WHEN** Solar is closed from another device while its page is open
- **THEN** the next save shows the login, and the page says that nothing was saved

### Requirement: The Access page chooses the protected pages
Access SHALL hold the password change and one switch per page that can be open, grouped by subject, under one sentence that says that the ticked pages ask for the installer password. It SHALL say in one line that Access, Electrical installation and Safety are always protected, without a control for them, naming Safety once it is listed. It SHALL send the choice only with the current password, and show it as saved once Nova confirmed it.

#### Scenario: First visit
- **WHEN** the installer opens Access on a unit where nothing was chosen
- **THEN** every switch is on but the one of Schedule

#### Scenario: Always protected
- **WHEN** the installer looks for Electrical installation on Access
- **THEN** it is named as always protected and has no switch

#### Scenario: Save refused
- **WHEN** the choice is saved with a wrong password
- **THEN** the page says so and the switches keep the unsaved choice

### Requirement: Opening a page says what it allows
Access SHALL say once, above the switches, that without the password anyone on the home network or on the charger's own Wi-Fi can change the page, and anyone on the Internet if the user opened access to it. The sentence of a page SHALL be shown while its switch is off, before the save.

#### Scenario: Page already open
- **WHEN** the installer opens Access again while Solar is open
- **THEN** its switch is off and its sentence is still shown

#### Scenario: Page without a sentence of its own
- **WHEN** the installer turns the switch of Vehicle off, and the access point password was changed
- **THEN** only the sentence above the switches is shown

### Requirement: Pages with more risk say more
Load shedding, Measurements, MQTT and Solar SHALL say that wrong values can stop load shedding from protecting the main breaker. Network SHALL say that the charger can be connected to another network, which can receive the MQTT password. Firmware SHALL say that any firmware can be installed, and that it could change everything, the electrical limits and the safety checks included, read the Wi-Fi and MQTT passwords, and stay after the page is protected again.

#### Scenario: Firmware switched off
- **WHEN** the installer turns the switch of Firmware off
- **THEN** its sentence is shown before the save, and nothing is sent

#### Scenario: Network switched off
- **WHEN** the installer turns the switch of Network off
- **THEN** its sentence, on the other network and the MQTT password, is shown before the save

### Requirement: Access warns about the factory password of the charger's own Wi-Fi
While the state carries `ap_password_default` and a page other than Schedule is open or being opened, Access SHALL say that the charger's own Wi-Fi still has its factory password, which anyone can find, that it starts by itself when the home Wi-Fi is lost, and that it is changed on Network.

#### Scenario: Page being opened
- **WHEN** the state carries `ap_password_default` and the installer turns the switch of Solar off
- **THEN** the warning is shown before the save

#### Scenario: Only Schedule open
- **WHEN** the state carries `ap_password_default` and only Schedule is open
- **THEN** the warning is not shown

### Requirement: The Firmware page holds the firmware and the restarts
Firmware SHALL show the versions of Nova and of the controller and offer the update, the restart of Nova and the factory reset. While it is open and without a session, an update and the restart SHALL ask for no password; a factory reset SHALL ask for it once, in its confirmation.

#### Scenario: Update on an open page
- **WHEN** Firmware is open and a user without a session chooses a Nova image
- **THEN** no password field is shown, and the image is sent after the confirmation, with no request to a protected resource before it

#### Scenario: Another firmware on an open page
- **WHEN** Firmware is open and a user without a session chooses a file that is not a Nova image
- **THEN** the confirmation for another firmware is shown without a password field, and nothing is sent before it

#### Scenario: Factory reset on an open page
- **WHEN** a user without a session starts a factory reset
- **THEN** one password field and the typed confirmation are asked, and nothing is erased with a wrong password

### Requirement: Links inside the UI lead to the page of the setting
A link of the UI to a setting SHALL open the page that holds it: the warning on the access point password, Network; the console that needs the installer, Access; the phase count that Load shedding misses, Electrical installation. Network and Electrical installation SHALL offer the restart of Nova that their settings need.

#### Scenario: Default access point password
- **WHEN** a user without a session follows the link of the warning on the access point password
- **THEN** the Network page opens

#### Scenario: Restart on an open Network page
- **WHEN** Network is open and a user without a session saves another host name, then confirms the restart
- **THEN** Nova restarts and no password is asked

### Requirement: The extra host names always ask for the password
Network SHALL hold the extra host names. While Network is open and there is no session, it SHALL show a login under their name in their place, SHALL NOT request them, and the rest of the page SHALL stay usable.

#### Scenario: Open Network page
- **WHEN** Network is open and a user without a session opens it, then logs in under Extra host names
- **THEN** the names are requested and shown only after the login, and what was typed elsewhere on the page is kept

#### Scenario: Closed from another device
- **WHEN** Network is closed from another device while a user without a session has it open
- **THEN** the page shows one login, its own

### Requirement: A new broker address asks for its password
While an MQTT password is stored, the page SHALL say, as soon as the host or the port is edited, that the password must be typed again or cleared, because Nova does not send it to another address.

#### Scenario: Host edited
- **WHEN** a password is stored and the installer edits the host
- **THEN** the sentence is shown beside the password field, before any save

#### Scenario: Saved without it
- **WHEN** the save is answered 422 naming `password` after a change of host
- **THEN** the password field is marked with that reason and the other fields keep their input

### Requirement: Old addresses lead to the new pages
The addresses `#wifi`, `#update` and `#installer` SHALL open Network, Firmware and the list of settings, and Back SHALL NOT return to the old address.

#### Scenario: Bookmark of the update page
- **WHEN** the user opens a bookmark that ends with `#update`
- **THEN** the Firmware page opens

#### Scenario: Bookmark of the installer page
- **WHEN** the user opens a bookmark that ends with `#installer`
- **THEN** the list of settings opens

## MODIFIED Requirements

### Requirement: The installer configures the MQTT connection
The MQTT section SHALL offer the MQTT connection settings and no measurement topic, and SHALL ask for the PIN like the other pages while it is protected and without an installer session. The password field SHALL never be filled from the device: it SHALL show only whether a password is set, and SHALL send a password only when the installer typed one or chose to clear it.

#### Scenario: Password left untouched
- **WHEN** the installer changes the user or the base topic and saves without touching the password field
- **THEN** the PUT carries no `password` field

#### Scenario: Refused by validation
- **WHEN** a PUT is answered 422 naming the host
- **THEN** the host field is marked with the reason and the other fields keep their input

#### Scenario: Base topic refused
- **WHEN** a PUT is answered 422 naming `base_topic`
- **THEN** the base topic field is marked with a reason that says measurement topics must not be under it

### Requirement: The schedule is an option
Settings SHALL offer a Schedule section, without an installer session while the page is open, as by default; its save SHALL carry the session when there is one. While the schedule is off it SHALL show only its switch, one line saying what it does, and "Clear the schedule" as long as something is stored; the mode selector SHALL NOT offer Scheduled. "Clear the schedule" SHALL, once confirmed, put every field back to its default in one request, with the switch on or off.

#### Scenario: First visit
- **WHEN** the user opens Schedule on a unit that never used it
- **THEN** only the switch and its line are shown

#### Scenario: Protected
- **WHEN** Schedule is protected and an installer logs in, then saves one slot
- **THEN** the slot is stored, and a user without a session who opens the page sees the login

#### Scenario: Goal on the Charge screen
- **WHEN** Schedule is protected, the mode is Scheduled and the goal is reached
- **THEN** the Charge screen of a user without a session still names the goal

#### Scenario: Turned on
- **WHEN** the user turns it on, saves one slot, and goes back to the Charge screen
- **THEN** the mode selector offers Scheduled

#### Scenario: Turned off in mode Scheduled
- **WHEN** the mode is Scheduled and the user turns the switch off, or presses "Clear the schedule"
- **THEN** the page says to choose another mode first, and nothing is sent

#### Scenario: Cleared while off
- **WHEN** the schedule is off with two slots, a goal and a zone stored, the mode is Off, and the user presses "Clear the schedule" and confirms
- **THEN** one request puts the default document, and the action is gone once it is accepted

#### Scenario: Clearing asks first
- **WHEN** the user presses "Clear the schedule", then cancels
- **THEN** the question named what would be lost, no request is sent, and every field is unchanged

#### Scenario: Way back to an older version
- **WHEN** a car waits by a pause of Nova's in mode Scheduled, and the user follows the guide: mode Off, remove the session limit, "Clear the schedule", one minute without "Settings not saved"
- **THEN** no `$FE` is sent at any step, and the stored record is in the format of the target image, in mode Off

#### Scenario: Schedule off in mode Scheduled
- **WHEN** a state shows mode `scheduled` with `schedule.enabled` false
- **THEN** the Charge screen says that the schedule is off and that another mode must be chosen, and offers the other modes

### Requirement: The UI is served from the firmware image within its size budget
The page SHALL load at most two assets, served from the firmware image. The image MAY also hold small files that phones and browsers request on their own. The gzip sizes of all these files, as embedded, SHALL total at most 126,976 B. The UI SHALL load no resource from any other origin, except a help text that the user opens. At load it SHALL request only its two assets and the API calls of the data flow, and over `https://` the manifest and its icon.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI files totalling more than 126,976 B gzip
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

### Requirement: Settings are split into sections with planned placeholders
Settings SHALL show Charger status, language and theme first, then Charge (Schedule, Solar, Load shedding, Vehicle), Connections (Network, MQTT, Measurements) and Charger (Electrical installation, Safety once it has a setting, Energy counter, Firmware, Access), then Developer, and Home Assistant as a placeholder. The History tab is a placeholder too. A placeholder SHALL show only that it is planned, with no control and no sample data.

#### Scenario: Open a planned section
- **WHEN** the user opens Home Assistant
- **THEN** the page says it is planned for a later version and offers no control

#### Scenario: Open MQTT
- **WHEN** the installer opens MQTT
- **THEN** the page offers the MQTT settings and the connection status, not a placeholder

#### Scenario: Open Measurements
- **WHEN** the installer opens Measurements
- **THEN** the page offers the measurement rows with their topics and values, not a placeholder

#### Scenario: Open Load shedding
- **WHEN** the installer opens Load shedding
- **THEN** the page offers the shedding settings and the shedding status, not a placeholder

#### Scenario: Open Solar
- **WHEN** the installer opens Solar
- **THEN** the page offers the solar option, not a placeholder

#### Scenario: Open Schedule
- **WHEN** the user opens Schedule without an installer session, with the default protection
- **THEN** the page offers the schedule option, not a placeholder and not a PIN

#### Scenario: No Installer entry
- **WHEN** the user opens Settings
- **THEN** no entry is named Installer, and every setting of the former page is on one page of its subject

#### Scenario: Open Vehicle
- **WHEN** the installer opens Vehicle
- **THEN** the page offers the four topics, not a placeholder

### Requirement: Installer access uses a PIN session kept by the tab
Protected pages SHALL require a PIN login, show a countdown while locked out, show the host on the login form when it is an extra host name, offer a Lock action that logs out, and return to the login on any installer 401. The token SHALL be kept only in page memory and in the session storage of the tab, so that a reload keeps the session. It SHALL be removed from the tab as soon as Lock is pressed, the page learns that the session ended, or the unit is no longer claimed.

#### Scenario: Token never persisted
- **WHEN** the installer logs in and uses installer pages
- **THEN** the token is in the session storage of that tab, and no other storage area, cookie or URL contains it

#### Scenario: Reload keeps the session
- **WHEN** the installer reloads the page while the session is live
- **THEN** the protected pages are shown without asking for the PIN

#### Scenario: Reload after the session ended
- **WHEN** the page reloads after Nova restarted, and the installer opens a protected page
- **THEN** the login is shown with "Session ended. Log in again.", and the token is removed

#### Scenario: Locked, then reloaded
- **WHEN** the installer presses Lock and reloads the page, even while another request is under way
- **THEN** the PIN is asked

#### Scenario: Update after the session ended
- **WHEN** the page reloads on the protected Firmware page after the session ended, and the installer starts an update
- **THEN** the login is shown and no image is sent

#### Scenario: Another tab
- **WHEN** the UI is opened in a new tab while the installer is logged in in the first one
- **THEN** the new tab asks for the PIN

#### Scenario: Storage refused
- **WHEN** the browser refuses the session storage
- **THEN** the login works, and a reload asks for the PIN again

#### Scenario: Lockout
- **WHEN** a login answers 429 with `retry_after_s: 30`
- **THEN** the form is disabled with a 0:30 countdown

#### Scenario: Recovery required
- **WHEN** the state reports `pin_status: recovery_required`
- **THEN** the UI explains that a USB erase is the only recovery and offers no PIN form

### Requirement: Destructive installer actions need a strong confirmation
Restart, factory reset, access-point password changes and the energy meter reset SHALL be sent only after an explicit confirmation. Factory reset SHALL also require the current PIN and a typed confirmation.

#### Scenario: Factory reset
- **WHEN** the installer starts a factory reset
- **THEN** nothing is sent until the PIN and the typed confirmation are given

#### Scenario: Meter reset
- **WHEN** the installer starts a meter reset
- **THEN** nothing is sent until the installer confirms that the total will be set to 0

### Requirement: The installer energy page offers reset and import
The Energy counter page SHALL show the meter total and offer a meter reset and an import of the controller total. The import SHALL show the controller total and the total it would set from the energy resource, SHALL send that controller total only after an explicit confirmation, and SHALL be unavailable while `import_allowed` is false or the controller total is null.

#### Scenario: Import offered
- **WHEN** the energy resource reports `controller_total_wh` 400000, `import_wh` 1200000 and `import_allowed` true
- **THEN** the page shows 400 kWh read from the controller and 1200 kWh as the new total, and sends nothing before the confirmation

#### Scenario: Import done
- **WHEN** the energy resource reports `import_allowed` false
- **THEN** the import is unavailable and the page says a meter reset allows an import

#### Scenario: Controller total changed
- **WHEN** an import answers 409 `controller_total_changed`
- **THEN** the page re-reads the energy resource and asks for confirmation again with the new values

### Requirement: The UI says where the voltage comes from
The charge details SHALL show the voltage from `measurements.voltage_mv` with a plain label of its source: measured by the meter, with the age of the reading, or the configured value. The Electrical installation page SHALL say, next to the nominal voltage field, that this value is used only while no measured voltage arrives and that a measured voltage is the voltage of one phase, and SHALL show the measured voltage when one is in use.

#### Scenario: Measured voltage
- **WHEN** the state shows `voltage_mv` 236400 with `voltage_source` `measured` and `age_ms` 42000
- **THEN** the charge details read about 236 V, marked as measured less than a minute ago

#### Scenario: Configured voltage
- **WHEN** the state shows `voltage_source` `nominal`
- **THEN** the charge details mark the voltage as the configured value

#### Scenario: Installer system page with a measured voltage
- **WHEN** the installer opens Electrical installation while `voltage_source` is `measured` at 236400 mV
- **THEN** the page shows the measured 236 V next to the nominal voltage field and says the field applies only without a measured voltage, and that a measured voltage is the voltage of one phase

### Requirement: Help opens in a small window on request
The Measurements, MQTT, Load shedding and Solar sections, and the extra host names of the Network section, SHALL offer a "?" button beside the settings that have a help text. Its accessible name SHALL name that setting. It SHALL open a window over the page with the help text; closing it SHALL return the focus to the button and leave the page and its unsaved edits as they were. The setup steps SHALL offer no "?" button. While a window of the UI is open, the page behind it SHALL NOT scroll.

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

#### Scenario: Help for a proxy
- **WHEN** the installer presses "?" beside Extra host names
- **THEN** the window says what to type there for an https address, and links to the guide on https access

#### Scenario: Help of a solar setting
- **WHEN** the user presses "?" beside Home battery with the UI in French
- **THEN** a window shows the French text of that topic, which says that battery first needs a grid value in W and not in VA

### Requirement: Firmware update closes the stream and shows its own progress
The firmware update page SHALL read the image descriptor in the browser, require the PIN again unless the page is open, show a confirmation with the controller and installer maximums for a non-Nova image, close the UI's event stream and wait for its close before uploading, retry the upload once after a `too_many_clients` refusal, show the upload progress, then show the restart and the version found after reconnecting.

#### Scenario: Phone back online during an upload
- **WHEN** the page closed its stream for an upload and the device fires `online` and becomes visible while the upload runs
- **THEN** no stream upgrade is attempted until the upload has ended

#### Scenario: Update through the access point
- **WHEN** an installer uploads an image through the access point
- **THEN** the UI's stream is closed first, so the upload is not refused with `too_many_clients`

#### Scenario: Rolled back
- **WHEN** after the restart the stream's `info` message shows the old version and the state carries `last_update_failed`
- **THEN** the UI says the update failed and the previous version runs

### Requirement: The time zone is proposed by the browser
The page SHALL offer the time zones that the browser knows, with the stored one selected, or the browser's own when none is stored. It SHALL work out the summer time rule itself and check it against the browser's own times for three years. It SHALL show the charger's local time, or that the charger does not know the time yet, where it asks for it, and that the slots wait.

#### Scenario: First use in France
- **WHEN** a phone set to Paris opens the page for the first time
- **THEN** Europe/Paris is selected and saving stores +60 min, summer time +120 min, from the last Sunday of March at 02:00 to the last Sunday of October at 03:00

#### Scenario: Check by eye
- **WHEN** the zone is stored and the clock is set
- **THEN** the page shows the charger's day and time in that zone, from the state

#### Scenario: Zone with irregular changes
- **WHEN** the chosen zone changes its time by no rule that repeats each year
- **THEN** the page stores the present offset without summer time and says that the user must save again after each change

#### Scenario: Time unknown
- **WHEN** `clock.state` is `unset`
- **THEN** the page says that the charger asks the time server set on the Network page, and that without one the slots do not start; it does not say that the Internet is missing or that waiting is enough

### Requirement: Settings follow changes without a refresh control
No page SHALL offer a refresh control. A settings page on display SHALL re-read its resource when the revision number of that resource in the latest state differs from the one in force when the page last sent its read, and once after every reconnect. A re-read SHALL NOT overwrite a value the user is editing; the field SHALL show that the value changed on the unit. Installer resources SHALL be read only by such a page, never from the event stream.

#### Scenario: Limits changed by another installer
- **WHEN** the installer limits page is open and a state arrives with a higher `installer.limits_rev`
- **THEN** the page reads `installer/limits` again and shows the new value without any user action

#### Scenario: Value edited while it changes on the unit
- **WHEN** the user is editing the installer maximum and the re-read returns another value
- **THEN** the draft is kept and the field says the value changed on the unit, with the new value

#### Scenario: Reconnect with an installer page open
- **WHEN** the stream reconnects after a Nova restart while an installer page is open
- **THEN** the page re-reads its resource once, gets 401 and shows the PIN form
