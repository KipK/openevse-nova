# web-ui Specification

## Purpose

Defines the embedded web interface of Nova: how it loads and stays in sync with the charger, how it reports the browser, Nova and controller health layers, how it sends commands and reports their outcome, and the Charge, Settings, installer and first-run behaviour, with its i18n, theme, accessibility and size rules.

## Requirements

### Requirement: The UI is served from the firmware image within its size budget
The page SHALL load at most two assets, served from the firmware image. The image MAY also hold small files that phones and browsers request on their own. The gzip sizes of all these files, as embedded, SHALL total at most 131,072 B. The UI SHALL load no resource from any other origin, except a help text that the user opens. At load it SHALL request only its two assets and the API calls of the data flow, and over `https://` the manifest and its icon.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI files totalling more than 131,072 B gzip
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

### Requirement: One read loads the state, then the event stream updates it
At start the UI SHALL read `GET /api/v1/state` once, then open the event stream on the page's host with `ws:` or `wss:` matching the page scheme. After that it SHALL update the displayed state and the unit information only from stream messages and SHALL NOT poll any resource.

#### Scenario: Before the first stream state
- **WHEN** the boot GET state is rendered and no stream state has arrived yet
- **THEN** its values are greyed and every control is disabled

#### Scenario: Normal start
- **WHEN** the UI starts on a reachable unit
- **THEN** it renders the GET state, opens the stream, shows the unit information from the stream's `info` message, and sends no further state or info request while the stream is open

#### Scenario: Page served behind a TLS proxy
- **WHEN** the page is loaded over `https://`
- **THEN** the stream is opened with `wss://` on the same host

### Requirement: Each received state replaces the whole view
The UI SHALL replace its view with each state received on the stream, resync or not, and SHALL NOT derive display from event messages. A state read by the boot GET SHALL NOT replace a state already received on the stream.

#### Scenario: Resync state after a slow period
- **WHEN** a state marked resync arrives
- **THEN** the view equals that state and no older value remains on screen

#### Scenario: Late boot response
- **WHEN** the stream's first state arrives before the boot GET response
- **THEN** the GET response is discarded

### Requirement: Loss of the browser connection is detected and shown
The UI SHALL treat the browser ↔ Nova connection as lost when the stream closes or errors, or when no message arrives for 12 s. It SHALL then grey every value with the time it was received, disable every command and show a message naming the connection between this device and the charger.

#### Scenario: Nova restarts silently
- **WHEN** Nova restarts and the stream receives nothing for 12 s
- **THEN** the UI shows "no connection to the charger" with greyed values and disabled commands

#### Scenario: Live after a keepalive
- **WHEN** a state arrives every 5 s with nothing changed
- **THEN** the UI never shows the connection as lost

### Requirement: The UI reconnects and resyncs without polling
After a loss the UI SHALL try to reopen the stream at once, then with a backoff of at most 10 s between attempts, and at once when the page becomes visible or the device comes online. The first state of the new stream SHALL be the resync. The UI SHALL reload itself when the build of an `info` message differs from the build of the first `info` message the page received.

#### Scenario: Reconnect after a Nova restart
- **WHEN** the stream reopens after a Nova restart
- **THEN** the view shows the new stream's first state and every pending command indication is cleared

#### Scenario: Firmware changed while the page was open
- **WHEN** after a reconnect the stream's `info` message reports a build different from the page's
- **THEN** the page reloads itself

### Requirement: A hidden page releases its stream
The UI SHALL close its event stream after the page has been hidden for 60 s, and at once when the page is frozen or hidden for the back-forward cache (`freeze`, `pagehide`), and SHALL reopen it when the page becomes visible or is resumed.

#### Scenario: Forgotten tab
- **WHEN** a tab with the UI stays in the background for 60 s
- **THEN** its stream is closed and the unit has one more free stream slot

### Requirement: A refused stream is explained
A stream that fails before opening SHALL be shown as refused by a reachable Nova when an HTTP response from Nova arrived less than 5 s before the attempt, else as no connection. A refused stream SHALL show the last state greyed, commands disabled, and a message that Nova answers but refused the live connection (too many pages or devices, or Nova busy) until the stream opens or an HTTP request fails, with retries on the backoff and no polling.

#### Scenario: Fifth viewer
- **WHEN** four stream clients are connected, a fifth page loads its state, and its upgrade fails with only an error and a close code 1006
- **THEN** that page shows its loaded state greyed, commands disabled, and the refused-connection message, not "no connection"

#### Scenario: Unit down at reconnect
- **WHEN** the stream closes, no HTTP response has arrived for more than 5 s, and the next upgrade fails
- **THEN** the page shows "no connection to the charger"

### Requirement: A stream reopened right after the page closed it is retried once
One upgrade failure within 3 s after the page closed its own stream (before a firmware upload, or before reloading for a new build) SHALL be retried at once without any message.

#### Scenario: Reopen after an upload refusal
- **WHEN** the page closed its stream for an upload, the upload was refused, and the first upgrade to reopen the stream fails 1 s later
- **THEN** the page retries the upgrade at once and shows no refused or lost message for that failure

### Requirement: A lost controller link is a major fault
While the state reports the link `down` or `unsupported`, the UI SHALL show a fault naming the charging controller, SHALL NOT show any current figure from the limits anywhere (no fallback current: no allowed maximum, no cap value in the details, no allowed-maximum mark on the limit track), SHALL show the last measurements greyed with their age or "—" when never observed, and SHALL disable the charge commands. This message SHALL read differently from the browser connection loss.

#### Scenario: RAPI link cut during a charge
- **WHEN** a fresh state reports `link: down` with `binding: comms_loss`
- **THEN** the UI shows the controller fault, no ampere value for the allowed maximum, greyed measurements with their age, and disabled charge commands

#### Scenario: Details during a link loss
- **WHEN** the details are opened while the state reports `link: down` and `limits.caps.comms_loss: 6000`
- **THEN** the caps are listed by name without any value, the allowed maximum reads "—", and no ampere value from the limits appears on the screen

#### Scenario: Both faults are distinguishable
- **WHEN** the screen with the controller fault and the screen with the browser connection lost are compared
- **THEN** their wording, symbol and position differ

### Requirement: Only charge commands stop while the controller cannot be reached
The charge commands are the mode, pause and resume, the permanent, temporary and session limits and their removal, Boost and its stop. While the controller link is not up or Nova is stalled, the UI SHALL disable only them and SHALL keep the installer actions available (login and PIN, installer limits and commissioning, Wi-Fi and system settings, access-point password, restart, factory reset, firmware update), each under its server-side guards.

#### Scenario: Installer actions during a link loss
- **WHEN** the state reports `link: down` and an installer is logged in
- **THEN** restart, firmware update, factory reset, Wi-Fi and system settings and the installer limits stay enabled, while mode, pause, resume, Boost and the limit controls are disabled

#### Scenario: Commissioning during a link loss
- **WHEN** an installer sets the installer maximum while the state reports `link: down` and the request answers 200
- **THEN** the UI says the value is saved and will be used when the controller answers again, and the Charge screen still shows no current figure

### Requirement: Nova's own stall is shown apart from the controller
While a fresh state reports status `unknown` with link `up`, the UI SHALL show that Nova is not updating charger data, hide the measurements, show no current figure from the limits (allowed maximum "—", caps without values, no allowed-maximum mark), and disable the charge commands, keeping the installer actions available. While the link is `syncing` it SHALL show an informational "connecting to the controller" state.

#### Scenario: Core stalled
- **WHEN** a state arrives with `status.kind: unknown`, `link: up`, every measurement stale and `limits.permitted_ma: 32000`
- **THEN** the UI shows the Nova data fault, not the controller fault, and no ampere value from the limits

#### Scenario: Installer maximum stored during a stall
- **WHEN** an installer sets the installer maximum while Nova is stalled and the request answers 504 `stored_apply_pending`
- **THEN** the UI says the value is stored and will apply when Nova resumes, and sends nothing again on its own

### Requirement: Stale measurements are never shown as live
A measurement whose `stale` flag is true SHALL be shown greyed with its age and SHALL NOT enter any figure shown as live, such as the power. The UI SHALL NOT show "updated N s ago" text for live values.

#### Scenario: Stale current
- **WHEN** `measurements.current_ma.stale` and `measurements.power_w.stale` are true
- **THEN** the current and the power are greyed with their age and no power is shown as live

### Requirement: The allowed maximum is the permitted current in every state
Every allowed-maximum figure SHALL equal `limits.permitted_ma` of the latest state, including with no vehicle connected. Its block SHALL be neutral, so that the status block alone carries the colour of the state, and amber while the controller link is lost or Nova is stalled.

#### Scenario: Unplugged with a 16 A user limit
- **WHEN** no vehicle is connected, the user limit is 16000 mA and the installer maximum is 32000 mA
- **THEN** the allowed maximum shows 16 A

#### Scenario: Charging
- **WHEN** a charge runs with nothing wrong
- **THEN** the block of the allowed maximum is neutral and the status block has the accent colour

### Requirement: Mode and state are shown apart
The UI SHALL always show the persistent mode separately from the charger status. A fault SHALL be shown as a status, never as a mode. The mode selector SHALL accept up to four modes without a layout change.

#### Scenario: Fault in mode Normal
- **WHEN** the status is `fault` and the mode is `normal`
- **THEN** the mode selector shows Normal and the status shows the fault with its code

### Requirement: The binding constraint leads, the details list every cap
The banner SHALL show the binding constraint first and at most one item plus a count of others. The details view SHALL list every cap of `limits.caps` with its value, the closed gates, the chosen limit, the allowed maximum, the measured current, voltage and power, the session energy and the session charge time, each measurement with its age when stale.

#### Scenario: Cable limit below the user limit
- **WHEN** `binding` is `cable` at 13000 mA and the user limit is 16000 mA
- **THEN** the banner names the cable and the details list cable 13 A and user 16 A

### Requirement: Session energy and charging time stay visible
The UI SHALL show `energy.session_wh` and `energy.session_charge_time_s` from the state, and keep showing them after a pause, a mode Off, a fault, a lost controller link and an unplug, until the next plug-in resets them.

#### Scenario: Fault after a session
- **WHEN** a fault occurs after 12.4 kWh were delivered
- **THEN** the session energy still shows 12.4 kWh

#### Scenario: After unplug
- **WHEN** the vehicle was unplugged after a 12.4 kWh session
- **THEN** the session energy still shows 12.4 kWh until the next plug-in

### Requirement: Commands are pending until a state confirms them
After a command is accepted the UI SHALL show it in progress until a later state confirms it, and SHALL show "not confirmed" after 5 s without confirmation. It SHALL allow one request in flight per control and SHALL NOT show success before confirmation.

#### Scenario: Pause confirmed
- **WHEN** a pause returns 200 and the next state has `requested.kind: pause` and `paused_by: user_pause`
- **THEN** the button leaves its in-progress state and shows the paused situation

#### Scenario: Change made by another client
- **WHEN** a limit change is accepted but the next states show another value set by another client
- **THEN** after 5 s the UI says the change is not confirmed and shows the state's value

### Requirement: Unknown outcomes are never retried automatically
After a 504 `outcome_unknown` or a network error once a command was sent, the UI SHALL NOT send that command again on its own, SHALL say the outcome is unknown and SHALL keep the retry control disabled until a state received after the error.

#### Scenario: Pause times out
- **WHEN** a pause answers 504
- **THEN** no second pause is sent, and the control is enabled again only after the next state

### Requirement: Refusals are explained from their code
The UI SHALL localise every refusal from its error code: a countdown for `too_soon` and `locked_out`, the named gates for `gate_closed`, the bounds for 422 with the draft reset to the state, a manual retry for 503 `busy`, the extra-host-name hint for `origin_rejected`, and the PIN form for an installer 401.

#### Scenario: Resume too soon
- **WHEN** a resume answers 409 `too_soon` with `retry_after_s: 42`
- **THEN** the UI shows a countdown from 0:42 and sends nothing on its own

### Requirement: The limit control edits a draft within the installer maximum
The limit control SHALL edit a draft in whole amperes from 6 A to the installer maximum, marking the allowed maximum and the installer maximum on its track. Incoming states SHALL NOT change the draft. It SHALL offer permanent or temporary, and SHALL disable temporary with an explanation while the clock is unset.

#### Scenario: Lower the limit during a charge
- **WHEN** the user sets 10 A permanent while charging at 16 A
- **THEN** the UI sends `limit_ma: 10000` and shows the change pending until a state confirms it

#### Scenario: Clock not set
- **WHEN** `clock.state` is `unset`
- **THEN** the temporary option is disabled with an explanation

### Requirement: The main action matches the situation
The main button SHALL offer "Switch back to Normal" in Off, "Pause" while Nova requests charging with a vehicle connected, "Start without badge" while one awaits a badge with remote start on, "Resume" during a user pause, "Resume without limit" when the session limit is reached without such a pause, whatever else waits, "Start" awaiting a manual start, a countdown with "Stay paused" during an automatic resume, "Stay paused" while waiting for sun or a slot, else nothing: no clickable placeholder.

#### Scenario: Automatic resume pending
- **WHEN** `paused_by` is `min_off_time` with `resume_in_ms: 42000`
- **THEN** the screen shows "Resumes in 0:42" and the action "Stay paused"

#### Scenario: Paused by the user without sun
- **WHEN** the mode is Solar, the user paused the charge and only the solar cap is under 6000 mA
- **THEN** "Resume" is offered, as with enough sun

#### Scenario: Waiting for sun
- **WHEN** the mode is Solar, a vehicle is connected and the charge is paused by Nova because the surplus is too small
- **THEN** "Stay paused" is offered without a countdown, and Boost is offered beside it to charge now

#### Scenario: Resume undone
- **WHEN** the user presses Resume without sun, then "Stay paused"
- **THEN** the screen says that the charge is paused until a resume, and offers "Resume"

#### Scenario: Session limit reached
- **WHEN** the closed gates are only `session_limit` and a vehicle is connected
- **THEN** "Resume without limit" is offered and sends the resume command

#### Scenario: Session limit reached at night in mode Solar
- **WHEN** the session limit is reached in mode Solar and there is no sun either
- **THEN** "Resume without limit" is offered, not "Stay paused"

#### Scenario: Waiting for a slot
- **WHEN** the mode is Scheduled, a vehicle is connected and the closed gates are only `schedule`
- **THEN** "Stay paused" is offered without a countdown, with Boost beside it

#### Scenario: Badge required
- **WHEN** a connected car waits for a badge in mode Normal
- **THEN** "Start without badge" is offered with remote start on, and no start is offered with it off

#### Scenario: Waiting for a start
- **WHEN** a connected car waits by `manual-start` in mode Normal, with or without room left by load shedding
- **THEN** "Start" is offered and sends the resume command; with any further gate closed no action is offered

### Requirement: Durations use one format
Every duration SHALL be shown as `m:ss` below one hour and `h:mm:ss` from one hour, in every screen and language, except the time of a session limit, its used part and its rest, the duration chosen for a limit or a Boost, and the time left of a Boost: they SHALL be shown in hours and minutes, as "45 min", "2 h" or "1 h 10".

#### Scenario: Long session
- **WHEN** `energy.session_charge_time_s` is 6120
- **THEN** the charging time reads `1:42:00`

#### Scenario: Time of a session limit
- **WHEN** a session limit of 7200 s has 4210 s counted
- **THEN** the screen shows "1 h 10 of 2 h" and "50 min left"

#### Scenario: Time left of a Boost
- **WHEN** a Boost has 5400 s left
- **THEN** the screen shows "1 h 30 left"

### Requirement: The Charge screen never scrolls
The Charge screen SHALL fit without vertical scrolling on portrait viewports from 360×640 to 430×932 and from 1280×720 upwards, in French and English, in every status, with every warning active at once.

#### Scenario: Smallest phone, French, all warnings
- **WHEN** the Charge screen is shown at 360×640 in French with a fault and every warning
- **THEN** its document height does not exceed the viewport

### Requirement: Status shows live and static diagnostics
The Status section SHALL show the controller link, clock, temperature, the total energy of Nova's meter (`energy.total_wh`) and warnings from the live state, and the Nova version and build, controller firmware, hostname, device id and network from the latest `info` message of the stream, with no request and no refresh control.

#### Scenario: Open Status
- **WHEN** the user opens Status
- **THEN** no request is made and the section shows the latest `info` message

#### Scenario: Network changes while Status is open
- **WHEN** an `info` message with another station RSSI arrives while Status is open
- **THEN** the section shows the new value without any user action

#### Scenario: Total energy
- **WHEN** a state shows `energy.total_wh` 1235000
- **THEN** Status shows 1235 kWh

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
- **THEN** the UI explains that only an erase recovers, with the button of the Wi-Fi board or by USB, and offers no PIN form

### Requirement: First run sets up the unit over the access point
On an unclaimed unit the UI SHALL run setup in this order: create the PIN and log in, optionally change the access-point password, set the installer maximum and the phase count, choose the Wi-Fi network and join it live, then an end page. The end page SHALL show Nova's new station address and its `<hostname>.local` name from the moment the join succeeded, and SHALL send no restart until the user asks to open Nova on the network.

#### Scenario: Fresh unit
- **WHEN** a phone opens the UI of an unclaimed unit over its access point
- **THEN** the setup starts at PIN creation, and after a successful join the end page shows the station IPv4 address and `http://<hostname>.local` before any restart is sent

#### Scenario: Wrong Wi-Fi password during setup
- **WHEN** the join of the Wi-Fi step ends `failed` with reason `wrong_password`
- **THEN** the UI stays on the Wi-Fi step, says the password was refused, keeps the chosen network and asks for the password again

### Requirement: Setup resumes on a claimed unit that is not set up
On a claimed unit that is not commissioned, or has no stored Wi-Fi network as read with the installer session from `installer/system`, the UI SHALL offer to continue setup, after an installer login unless the tab still holds a live session: at the installer maximum step when not commissioned, else at the Wi-Fi step. Opened through the access point while `info.network.join` shows a successful join, the UI SHALL show the end page without asking for a login first.

#### Scenario: Reload mid-setup
- **WHEN** the page reloads after the installer maximum was set and before any Wi-Fi network was stored, with the session still live
- **THEN** `installer/system` shows no SSID and setup resumes at the Wi-Fi step, without asking for the PIN

#### Scenario: Setup continued in another browser
- **WHEN** the UI is opened in another browser after the installer maximum was set and before any Wi-Fi network was stored
- **THEN** after login, setup resumes at the Wi-Fi step

#### Scenario: Browser opened after the join
- **WHEN** the UI is opened at `http://192.168.4.1/` in another window or browser after a successful join
- **THEN** the end page shows the new address with no login, and "Finish: switch off the setup network and open Nova on my network" asks for the PIN only when it is used, then restarts Nova

### Requirement: A refused first claim is treated as a possible takeover
When creating the first PIN answers 409 `pin_already_set`, the UI SHALL first log in with the same PIN and continue setup if that succeeds. When that login fails, or a login answers 401 while the state reports `pin_status: claimed` on a unit the user is setting up, the UI SHALL warn that someone else may have claimed the unit and SHALL tell how to erase it, with the button of the Wi-Fi board or by USB.

#### Scenario: Someone claimed first
- **WHEN** the first-PIN request answers 409 `pin_already_set`
- **THEN** the UI shows the possible-takeover warning with the erase instructions

### Requirement: Commissioning warns before charging can start
Before sending the first installer maximum, the UI SHALL show that a plugged-in vehicle starts charging about 60 s after it is set, emphasised when `vehicle_connected` is true, and SHALL send it only after an explicit confirmation on that screen.

#### Scenario: Vehicle plugged during setup
- **WHEN** the installer maximum step is shown with `vehicle_connected: true`
- **THEN** the emphasised warning is visible and nothing is sent before the user confirms

### Requirement: The Wi-Fi section scans and accepts a hidden network
The Wi-Fi section SHALL show the current network status, list scanned networks by signal with their open or secured mark, allow a manual SSID for a hidden network, and apply the choice with the installer session through a Wi-Fi join, on the access point and through the station alike, showing the join's outcome. SSIDs SHALL be rendered as plain text.

#### Scenario: Scan busy
- **WHEN** a scan answers 503 `busy`
- **THEN** the UI offers "Scan again" and the manual entry, and retries nothing on its own

#### Scenario: Scan failed
- **WHEN** a scan answers 503 `scan_failed`
- **THEN** the UI says the scan failed, never "no network found", and offers "Scan again" and the manual entry

#### Scenario: Hostile SSID
- **WHEN** a scanned SSID contains markup characters such as `<img src=x onerror=…>`
- **THEN** it is shown as literal text and no script runs

#### Scenario: Network changed through the station
- **WHEN** the installer picks another network in the Wi-Fi section opened at Nova's station address
- **THEN** before sending, the UI says Nova leaves the network for a few seconds and names `http://<hostname>.local` for the case where the page loses Nova; it then sends `POST /api/v1/installer/wifi-join`, shows "Connecting…", and once Nova answers again shows the join's outcome, with no "applies at the next restart" notice

#### Scenario: Join while Nova is busy
- **WHEN** a join request answers 503 `busy`
- **THEN** the UI says Nova is busy, sends the same request again every 3 s for at most 30 s, one request at a time, and then offers "Try again"

### Requirement: The Wi-Fi section shows a change as applied only when Nova confirms it
The Wi-Fi section SHALL show a Wi-Fi change as applied only on the join's own `joined` outcome, the join's own number being the one that follows the number shown before the request when the reply was lost, or, when Nova reports no join, when `info.network.station` names the chosen SSID with an address and that SSID differs from the one before the request; it SHALL never show a failure without an answer from Nova.

#### Scenario: Join reply lost through the station
- **WHEN** the join request fails on a network error and Nova answers again with a join number above the one shown before the request
- **THEN** the UI shows that join's outcome as its own

#### Scenario: Join reply lost and Nova restarted
- **WHEN** the join request fails on a network error and Nova answers again with no join in `info`
- **THEN** the UI shows the change as applied only if `info.network.station` names the chosen SSID with an address and that SSID differs from the one before the request; with the same SSID it says that Nova is on that network and that the new password is not confirmed; otherwise it says the change did not apply

#### Scenario: Nova gone after a join on the access point
- **WHEN** a join was sent through the access point and Nova has not answered at 192.168.4.1 for 60 s, without a join outcome
- **THEN** the UI shows how to reach Nova on the chosen network, with `http://<hostname>.local`, keeps checking, and shows no failure

#### Scenario: Nova not back after a change through the station
- **WHEN** Nova has not answered 60 s after a join request sent through the station
- **THEN** the UI shows how to reach Nova on the chosen network, with `http://<hostname>.local`, keeps checking, and shows no failure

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

### Requirement: Destructive installer actions need a strong confirmation
Restart, factory reset, access-point password changes and the energy meter reset SHALL be sent only after an explicit confirmation. Factory reset SHALL also require the current PIN and a typed confirmation.

#### Scenario: Factory reset
- **WHEN** the installer starts a factory reset
- **THEN** nothing is sent until the PIN and the typed confirmation are given

#### Scenario: Meter reset
- **WHEN** the installer starts a meter reset
- **THEN** nothing is sent until the installer confirms that the total will be set to 0

### Requirement: Warnings are discrete and lead to their detail
Warnings SHALL appear as discrete badges that open their detail and SHALL NOT enlarge the Charge screen. `ap_password_default` SHALL offer the access-point password change.

#### Scenario: Default access-point password
- **WHEN** the state carries `ap_password_default`
- **THEN** a badge opens a detail with the access-point password action

### Requirement: Every text comes from a locale file
Every user-visible text, including accessible names and placeholders, SHALL come from the French or English locale file. A missing key SHALL fall back to English, then to the key.

#### Scenario: Literal text in a component
- **WHEN** a component contains a literal user-visible text
- **THEN** the UI lint fails

#### Scenario: Missing French key
- **WHEN** a key exists in the English file only and the UI runs in French
- **THEN** the English text is shown

### Requirement: Light and dark themes meet WCAG AA
The UI SHALL offer automatic, light and dark themes. Every text-on-colour pair SHALL have a token per theme, with a contrast of at least 4.5:1 for text and 3:1 for large text and interface graphics in both themes. The empty part of the status block MAY be mixed from two tokens: a browser test SHALL then measure its text. The fill, the dashed line and the large icon of that block repeat what the screen says in words, and are exempt from the 3:1 of graphics.

#### Scenario: Token pair under AA
- **WHEN** a declared text and background token pair has a contrast below its threshold in either theme
- **THEN** the contrast check fails

### Requirement: Status never relies on colour alone
Every status, banner level and freshness state SHALL carry a symbol and words in addition to colour. Interactive targets SHALL be at least 44 px, keyboard operable with a visible focus, and animations SHALL stop under `prefers-reduced-motion`.

#### Scenario: Greyscale reading
- **WHEN** the Charge screen is viewed without colour
- **THEN** each banner level and the fault state are still identifiable by symbol and text

#### Scenario: Reduced motion
- **WHEN** the system asks for reduced motion
- **THEN** no element of the UI animates

### Requirement: The developer zone hosts the console view
The Developer section SHALL host the console view of the debug console, readable without a session, with its installer-only controls locked without a session, and SHALL show the flash erase counters and the build. The console view SHALL receive the console over the event stream by subscription, resubscribing with its last cursor after each reconnect and unsubscribing when it closes, and SHALL NOT poll.

#### Scenario: Developer zone without a session
- **WHEN** a user without an installer session opens the console from the Developer section
- **THEN** the console log is readable and the controller command controls are locked

#### Scenario: Full-screen console
- **WHEN** a user expands Developer in Settings
- **THEN** the build, flash counters and console launcher are available without subscribing
- **WHEN** the user opens the console
- **THEN** a full-screen dialog shows the scrollable log and keeps the close button visible
- **WHEN** the user closes it with the button, Escape or browser Back
- **THEN** the console unsubscribes and focus returns to the launcher in Settings

#### Scenario: Console without polling
- **WHEN** the console view is open for 60 s and the stream reconnects once
- **THEN** no HTTP request reads the console, and after the reconnect the view resubscribes with the cursor of its last console message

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

### Requirement: One HTTP request at a time
The UI SHALL have at most one HTTP request to Nova in flight. Further requests SHALL wait in a queue, and a queued command SHALL be dropped, never sent, when commands are no longer allowed (connection lost, controller link down, Nova stalled). The reading of a help text does not go to Nova: it SHALL neither wait in this queue nor delay it. The state reads that follow an update's progress run beside the upload, one at a time, outside this queue.

#### Scenario: Two actions through the access point
- **WHEN** the user pauses while a re-read of an installer resource is in flight, with the stream open through the access point
- **THEN** the pause is sent after the re-read has ended, and the page never has more than two connections open

#### Scenario: Queued command after a connection loss
- **WHEN** a command waits in the queue and the stream is declared lost
- **THEN** the command is never sent and its control shows it was not sent

#### Scenario: Slow help text
- **WHEN** a help text has not arrived yet and the page refreshes its values from Nova
- **THEN** the request to Nova is sent at once

#### Scenario: State read during an upload
- **WHEN** an image is being uploaded with the stream closed and the page reads the state for the progress
- **THEN** the page has two connections open at most, the upload and that read

### Requirement: Stop and stay-paused are confirmed by the state that proves them
A mode Off SHALL be shown as confirmed only when a state shows mode `off` with the returned settings revision and `requested.kind: pause`, and while mode is `off` and the status is still charging the main action SHALL read "Stopping…" without being clickable. "Stay paused" SHALL be shown as confirmed only when a state shows `paused_by: user_pause`.

#### Scenario: Off while charging
- **WHEN** mode Off answers 200 and the next state shows mode `off` but `requested.kind: run` and status charging
- **THEN** the command stays in progress and the main action reads "Stopping…" until a state shows `requested.kind: pause`

#### Scenario: Stay paused during the minimum off time
- **WHEN** "Stay paused" answers 200 while `paused_by` is `min_off_time`, and the next state still shows `min_off_time`
- **THEN** the command is not shown as confirmed until a state shows `paused_by: user_pause`

### Requirement: Credentials do not linger in the browser
A PIN, a new or current PIN, a Wi-Fi password or an access-point password SHALL never appear in a URL, in browser storage or in the browser console, and its field SHALL be cleared once its request is sent. Credential forms SHALL be posted by script only (`method="post"`, default submission prevented).

#### Scenario: Login fields after sending
- **WHEN** a login request has been sent, whatever its answer
- **THEN** the PIN field is empty and no URL, storage area or console line holds the PIN

### Requirement: The Wi-Fi password is sent only in a Wi-Fi join
The Wi-Fi password SHALL be sent only in a Wi-Fi join request: left out only when the chosen network is the stored one and the user typed no new password, sent empty for an open network, and otherwise sent as typed.

#### Scenario: Stored network joined again without a new password
- **WHEN** the installer joins the stored network again and leaves the password field empty
- **THEN** the join request carries no `wifi_psk` member

#### Scenario: Wi-Fi network changed without a new password
- **WHEN** the installer picks another network than the stored one and leaves the password field empty
- **THEN** the join request carries `wifi_psk` as an empty string, never the absent member

#### Scenario: Open network chosen
- **WHEN** the installer picks another network that is open
- **THEN** the join request carries `wifi_psk` as an empty string, never the absent member

#### Scenario: System form carries no Wi-Fi field
- **WHEN** the installer saves the system form
- **THEN** the system PUT carries neither `wifi_ssid` nor `wifi_psk`

### Requirement: The portal window offers the real browser
When the UI is opened at `http://192.168.4.1/?portal` without the marker `from` (on Android, in an Android System WebView only), the first page SHALL offer, before any login, "Open in browser" where the system allows it (primary), "Continue here" (secondary, with a note that Android may close the window during the join), and the address with a copy action and the `.local` name. The page SHALL read the hostname with `GET /api/v1/info` on the access point, not only from the stream.

#### Scenario: Continue here
- **WHEN** the user chooses "Continue here"
- **THEN** the setup runs in the portal window, `?portal` is dropped from its address, and its end page offers "Open in browser" again with the station address and `.local` name

#### Scenario: Hostname without the stream
- **WHEN** the portal window's stream delivers no `info`, and `GET /api/v1/info` answers
- **THEN** "Open in browser" targets `<hostname>.local` and the `.local` address is shown

#### Scenario: Marker removed from the address
- **WHEN** the page reads `portal` or `from` in its address
- **THEN** it drops them with no reload (at load for a page with `from`, on "Continue here" for the portal window)

#### Scenario: Android Chrome on the portal URL
- **WHEN** Android's captive-portal app opens Chrome (user agent without `; wv)`) on `http://192.168.4.1/?portal`
- **THEN** the page shows the setup, never the portal step or "Open in browser", and `portal` is removed from the address

#### Scenario: Page opened by the escape
- **WHEN** the browser opens the escape link, whose address carries `from=portal` (with or without `?portal`)
- **THEN** the page shows the setup (welcome, claim or login), never the portal step and never "Open in browser", and the marker is removed from the address

### Requirement: The browser offer depends on the system
On Android the browser offer SHALL be the link `intent://<hostname>.local/?from=portal#Intent;scheme=http;end`, with the unit's hostname (the access-point address until it is known). On an iPhone, an iPad or a Mac it SHALL navigate to `/success.html` on 192.168.4.1, a static page whose content is Apple's captive-portal success page, with a hint naming `http://192.168.4.1` for when no browser opens. On other systems there SHALL be no browser offer.

#### Scenario: Portal window on Android
- **WHEN** the OS opens `http://192.168.4.1/?portal` in a portal window whose user agent contains `Android`
- **THEN** the first page shows "Open in browser" linking to `intent://<hostname>.local/?from=portal#Intent;scheme=http;end`, "Continue here", and the address with a copy action

#### Scenario: Portal sheet on an iPhone
- **WHEN** the OS opens `http://192.168.4.1/?portal` in a portal sheet whose user agent names an iPhone or an iPad
- **THEN** the first page's "Open in browser" navigates to `/success.html`, and "Continue here" and the address with a copy action are shown too

#### Scenario: Desktop browser on the portal marker
- **WHEN** `http://192.168.4.1/?portal` is opened by a user agent that is neither Android nor Apple (`iPhone`, `iPad`, `Macintosh`)
- **THEN** the first page shows no "Open in browser", and shows "Continue here" and the address

#### Scenario: Mac captive window
- **WHEN** macOS opens `http://192.168.4.1/?portal` in its captive-portal window, with a user agent that contains `Macintosh`
- **THEN** the first page's "Open in browser" navigates to `/success.html`, with the hint naming `http://192.168.4.1`, and "Continue here" and the address with a copy action are shown too

### Requirement: The end page follows Nova to its new address
The end page SHALL say that the Wi-Fi change is already done and offer one primary action, "Finish: switch off the setup network and open Nova on my network", sending the installer restart at once with an unlocked session, else after the PIN. It SHALL offer no "Open in browser" outside the captive-portal window. It SHALL navigate to the station address only after that address answers, and after 60 s without an answer show the address and the `.local` name. Copy SHALL work on plain HTTP.

#### Scenario: Back on the home network
- **WHEN** the user taps "Finish: switch off the setup network and open Nova on my network" in a browser, Nova restarts, and the phone returns to the home network
- **THEN** the page navigates to `http://<station address>/` only after a request to that address has been answered

#### Scenario: Phone does not return to the home network
- **WHEN** no request to the station address is answered within 60 s of the restart
- **THEN** the page shows the address, `http://<hostname>.local`, and a hint to reconnect the phone to the chosen network, and it keeps checking

#### Scenario: One action in the browser
- **WHEN** the end page is shown in a browser (not the captive-portal window) with an unlocked installer session
- **THEN** it shows no "Open in browser" and one primary action that sends the restart at once; with a locked session the action asks for the PIN first and then sends the restart

#### Scenario: Copy without a secure context
- **WHEN** the user taps the copy action on the end page served at `http://192.168.4.1/`
- **THEN** the station address is copied to the clipboard, and the page says so

### Requirement: The installer chooses the phase count
The commissioning step and the installer limits page SHALL offer the phase count as a choice between single-phase and three-phase, with single-phase preselected at commissioning. The choice SHALL state the assumption that the vehicle uses every phase of the charger with a balanced load, and that current limits stay per phase. The nominal voltage field SHALL be labelled as the voltage per phase, line to neutral in three-phase.

#### Scenario: Commissioning step
- **WHEN** the installer maximum step of the setup is shown
- **THEN** single-phase is selected, three-phase can be chosen, and the request sent after confirmation carries the chosen `phases`

#### Scenario: Defaulted phase count
- **WHEN** the limits page reads `phases_defaulted` true
- **THEN** it asks the installer to confirm the phase count

#### Scenario: Installer changes the phase count
- **WHEN** the installer selects three-phase on the limits page and saves
- **THEN** the PUT carries `phases` 3 with the unchanged installer maximum

### Requirement: Power comes from Nova's meter
Every power figure SHALL show `measurements.power_w` from the state. The UI SHALL NOT compute power from the current and the voltage.

#### Scenario: Three-phase charge
- **WHEN** a state shows `measurements.power_w` 11040, fresh, with `current_ma` 16000 and `voltage_mv` 230000
- **THEN** the power reads about 11 kW, not 3.7 kW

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

### Requirement: The UI explains the firmware update hold and its refusal
The UI SHALL name the gate `firmware_update` as "Firmware update in progress" wherever closed gates are shown. On the firmware update page, it SHALL answer a 409 `charge_in_progress` with a message that the upload is refused while a charge runs and can be retried once the charge is paused or ended, and SHALL send nothing on its own.

#### Scenario: Upload refused during a charge
- **WHEN** the firmware update page posts an image and gets 409 `charge_in_progress`
- **THEN** the page shows that a charge is in progress, offers to retry, and does not retry by itself

#### Scenario: Second viewer during an update
- **WHEN** a second browser shows the Charge screen while another installer's upload holds the charger
- **THEN** the closed gate is shown as "Firmware update in progress"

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

### Requirement: Load shedding is an option
Load shedding SHALL be an option that the installer turns on, off by default. While it is off, the Load shedding section SHALL show only the switch with its explanation, and SHALL keep the stored settings for the next time.

#### Scenario: Option off
- **WHEN** the installer opens the Load shedding section with load shedding off
- **THEN** only the switch and its explanation are shown, and turning it on shows the settings with their stored values

### Requirement: The installer configures load shedding
While load shedding is on, the Load shedding section SHALL offer the installer the shedding settings, each with one short line, with an example where it helps to type the value, and SHALL ask for the PIN like the other installer pages without an installer session. It SHALL say which measurement a limit needs when it is missing.

#### Scenario: Power limit without a power topic
- **WHEN** a power limit is set and no grid power source is configured
- **THEN** the page says that the power limit needs the grid power, with a link to Measurements once the limit is saved

#### Scenario: Current limit on one phase
- **WHEN** the installer phase count is 1
- **THEN** the line of the current limit says that it is for a meter that gives only amps, and on three phases that it counts the car, each with the main breaker as its example

#### Scenario: Refused by validation
- **WHEN** a PUT is answered 422 naming `refresh_delay_s`
- **THEN** the refresh delay field is marked with the reason and the other fields keep their input

### Requirement: The Load shedding section shows what shedding sees
The Load shedding section SHALL show the shedding state, the cap, each input it uses with its value and age, and, in fallback, the reason in plain words and what Nova does about it (pause or 6 A). It SHALL follow the state without a refresh control.

#### Scenario: Meter data too old
- **WHEN** `shedding.reason` is `input_stale` for grid power with fallback `stop`
- **THEN** the page says that the meter has not sent a recent value and that charging is paused until it does

#### Scenario: Waiting for readings
- **WHEN** `shedding.reason` is `waiting_readings`
- **THEN** the page says that Nova is waiting for a second meter reading before charging resumes

### Requirement: The Charge screen names load shedding
When load shedding binds or pauses the charge, the banner SHALL name load shedding and, in fallback or for the overrun signal, the reason in plain words, instead of "below minimum current", and the details view SHALL list the load shedding cap.

#### Scenario: Limited by shedding
- **WHEN** `binding` is `load_shedding` at 11000 mA and `shedding.reason` is null
- **THEN** the banner says the current is reduced to protect the house supply, and the details list load shedding 11 A

#### Scenario: Paused for lack of room
- **WHEN** `binding` is `load_shedding` at 4000 mA, `shedding.state` is `active` and `shedding.reason` is null
- **THEN** the banner says charging is paused because the house uses too much, and that it resumes by itself

#### Scenario: Paused in the 6 A fallback
- **WHEN** `shedding.fallback` is `min`, `binding` is `load_shedding` below 6000 mA and `shedding.reason` is not `overrun_signal`
- **THEN** the banner says that the last meter values left no room for the car and that charging waits for new ones

#### Scenario: Paused by the fallback
- **WHEN** `binding` is `load_shedding` at 0 mA and `shedding.reason` is `input_stale`
- **THEN** the banner says charging is paused because the meter has not sent a recent value

#### Scenario: Reduced or paused by the overrun signal
- **WHEN** `binding` is `load_shedding`, `shedding.reason` is `overrun_signal`, and the cap is 6000 mA, then 0 mA, in `active` or in the fallback `min`, and nothing else holds the charge
- **THEN** the banner names the limit exceeded signal, with the current for the first, and says for the second that charging is paused and resumes by itself

#### Scenario: Paused by the overrun signal before a start
- **WHEN** the overrun signal pauses the charge and `closed_gates` holds `manual_start`
- **THEN** the banner names the limit exceeded signal and promises no resume, and Start is offered

### Requirement: Shedding texts are written for non-technical users
Every shedding text of the UI SHALL use everyday words, at most two short sentences per help line, and no protocol term (no "retained", "payload", "topic rev", "N1"), in English and French.

#### Scenario: Readability review
- **WHEN** the shedding texts are reviewed by a reader without technical background
- **THEN** each text is understood without explanation, or it is rewritten before the change is archived

### Requirement: The installer configures measurements
The Measurements section SHALL offer one row per measurement, with its name, one short line on what to send, its source, any MQTT topic and its latest value, and the option "Use retained values" below the rows. One save SHALL store them all. It SHALL ask for the PIN like the other installer pages without an installer session, and SHALL offer disabled, MQTT or HTTP for each row.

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

### Requirement: Useful measurement rows come first
Grid power, the voltage, every measurement that a limit of load shedding or the stored solar settings use and every measurement whose source is stored SHALL be shown unfolded. The others SHALL be folded under one line that names them. On a single-phase unit the L1 row SHALL be named as the phase the charger is on, and L2 or L3 SHALL appear only while its source is stored, so that it can be cleared.

#### Scenario: Load shedding off
- **WHEN** load shedding is off, and only the grid power source is stored
- **THEN** grid power and the voltage are shown, and the currents and the received power limit are folded

#### Scenario: Current limit on three phases
- **WHEN** load shedding is on with a current limit on a three-phase unit and no current source is stored
- **THEN** the L1, L2 and L3 rows are unfolded and marked as used by load shedding, even though no measurement at all is set up

#### Scenario: Stored topic of an unused measurement
- **WHEN** a power limit topic is stored and load shedding is off
- **THEN** its row is unfolded with its topic

#### Scenario: Single-phase unit
- **WHEN** the installer phase count is 1 and no L2 or L3 source is stored
- **THEN** the L1 row is named as the current of the phase the charger is on, and no L2 or L3 row exists

#### Scenario: Car first
- **WHEN** the solar option is on with the grid surplus and car first
- **THEN** grid power and battery power are unfolded, and solar power for the car is folded

#### Scenario: Battery first without battery power
- **WHEN** the solar option is on with battery first and no battery power source is stored
- **THEN** the battery power row is unfolded and not marked as used, because battery first works without it

#### Scenario: Solar option off
- **WHEN** the solar option is off and no source of battery power or solar power for the car is stored
- **THEN** both rows are folded with the others

### Requirement: Each measurement row says what it is for
A row SHALL always say its unit, and the voltage and the received power limit that they are optional. It SHALL be marked as used by load shedding while a stored limit needs it, and as used by solar charging while the stored solar settings need it. Its help SHALL say when it is needed and when to leave it empty.

#### Scenario: Grid power needed
- **WHEN** load shedding is on with a power limit
- **THEN** the grid power row is marked as used by load shedding

#### Scenario: Required and optional topics
- **WHEN** the installer opens Measurements with load shedding off
- **THEN** the voltage row says that it is optional, no row is marked as used by load shedding, and the help of grid power and of the currents says which limit needs them

#### Scenario: Power limit row
- **WHEN** the installer unfolds the other measurements
- **THEN** the row is named "Power limit received" and says that the value comes from an external source, so that nobody types a limit in it

#### Scenario: Voltage not set
- **WHEN** no voltage source is stored
- **THEN** the voltage row says that it is optional, and its help says that Nova then uses the voltage set by the installer

#### Scenario: Used by both
- **WHEN** load shedding is on with a power limit, and the solar option is on with the grid surplus
- **THEN** the grid power row is marked as used by both

### Requirement: The voltage row names both of its uses
The voltage row SHALL say to send the voltage that the charger receives, with the usual values in Europe and in the US (230 V and 240 V) and the two usual mistakes (120 V and 400 V). Its help SHALL say that it is the voltage of one phase, which value belongs to which region, and that the energy count and the power limit of load shedding both use it.

#### Scenario: Voltage used by the power limit
- **WHEN** load shedding is on with a power limit of 9000 W and the installer opens Measurements
- **THEN** the voltage row says not to send 120 V, because with the house at 3000 W the car may take 26 A at 230 V but 50 A if the topic sends 120 V

### Requirement: The received power limit row says when it applies
The row "Power limit received" SHALL say that the value must be sent retained, unless its source is HTTP. Its help SHALL say that it can only lower the power limit of load shedding, that a save or a restart forgets it, and that the limit of the Load shedding section applies until a value arrives.

#### Scenario: Limit forgotten by a save
- **WHEN** a limit of 4000 W was received live, the configured limit is 9000 W, and the installer saves either section
- **THEN** the row says that nothing arrived yet, until the limit is received again, and its help says that the power limit of Load shedding applies meanwhile

#### Scenario: Retained limit with the option off
- **WHEN** "use retained values" is off and the broker holds a retained power limit
- **THEN** the row shows that limit after the save, marked as retained

#### Scenario: Limit over HTTP
- **WHEN** the installer chooses HTTP for the received power limit
- **THEN** the row does not speak of a retained message, and its help says that the power limit of Load shedding applies until a value arrives

### Requirement: Measurement rows show live values or what is wrong
Each row SHALL show its latest value, or why it is refused, with its age, or that it is not set up or that nothing arrived yet. It SHALL mark a retained value, and a value that load shedding reports as too old or refuses. For MQTT rows the page SHALL report broker outages and link to MQTT. It SHALL read the values when it opens and refresh them while it stays visible, at most every 5 s.

#### Scenario: Reading with an error
- **WHEN** the latest grid power reading is the error `not_a_number`
- **THEN** the grid power row says that the topic receives a value that is not a number, with its age

#### Scenario: Only retained messages
- **WHEN** MQTT is connected, "use retained values" is off, and the grid power topic is stored but has no reading
- **THEN** the row says that nothing arrived yet, and that the ignored messages are counted on the MQTT page

#### Scenario: Retained reading
- **WHEN** the grid power reading has `retained` true
- **THEN** the row shows the value with a marker saying it is a retained value whose measurement age is unknown

#### Scenario: Meter stopped
- **WHEN** the state reports the grid power input of load shedding as `stale`, and its latest value is 300000 ms old
- **THEN** the row shows the value, its age and that it is too old

#### Scenario: Impossible value
- **WHEN** a meter sends milliamperes, the latest current reads 12000 A, and the state reports this input of load shedding as `error`
- **THEN** the row shows the value, its age and that load shedding refuses it

#### Scenario: Broker not connected
- **WHEN** a row uses MQTT and `mqtt_state` is `backoff`
- **THEN** the page says that no new value arrives over MQTT because Nova is not connected to the broker, with a link to MQTT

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

### Requirement: Saving MQTT or measurement settings warns while load shedding is on
While load shedding is on, the MQTT section and the Measurements section SHALL each warn, before saving, that charging pauses or drops to 6 A until two new meter values arrive, which can take more than a minute, and that it stays so without any one of the inputs that load shedding needs.

#### Scenario: Save with shedding on
- **WHEN** load shedding is on and the installer opens the MQTT or the Measurements section
- **THEN** the warning is shown beside the save button

#### Scenario: Save that removes a needed topic
- **WHEN** load shedding is on with a power limit and the installer removes the grid power source, or turns off MQTT while it supplies grid power
- **THEN** the warning shown before the save says that charging stays paused or at 6 A without it

### Requirement: Links between the settings pages never drop unsaved edits
While a form of the MQTT, Measurements, Load shedding or Solar section holds an unsaved edit, the section SHALL show, in place of each link to MQTT or Measurements, that the installer must save first. In Load shedding it SHALL add that charging pauses or drops to 6 A until the values arrive.

#### Scenario: Limit typed but not saved
- **WHEN** the installer types a current limit, no current source is stored, and nothing is saved yet
- **THEN** the page says to save first and then set the current in Measurements, with no link

#### Scenario: Limit saved
- **WHEN** that current limit is then saved
- **THEN** the link to Measurements is shown, and the current rows it opens are unfolded and marked as used by load shedding

#### Scenario: Topic typed while MQTT is off
- **WHEN** MQTT is off and the installer has typed a topic without saving
- **THEN** the page says to save first and then turn MQTT on, with no link

#### Scenario: Solar setting typed but not saved
- **WHEN** the installer chooses car first, no battery power source is stored, and nothing is saved yet
- **THEN** the Solar section says to save first and then open Measurements, with no link

### Requirement: A save after lost settings points to the other page
Once the web UI has seen the warning `mqtt_config_unreadable` become active, the MQTT and the Measurements section SHALL each say that its settings were lost, until a save of that section is confirmed, even if the warning ends before. After a save, the page SHALL link to the other section while that one is still lost. While the measurements are lost, every measurement row SHALL be unfolded and the notice SHALL name "Power limit received".

#### Scenario: Connection saved after a damaged record
- **WHEN** the warning is active and the installer saves the MQTT section
- **THEN** the page says that the measurement topics were lost too, with a link to Measurements

#### Scenario: Measurements saved after a damaged record
- **WHEN** the warning is active and the installer saves the Measurements section
- **THEN** the page says that the MQTT settings were lost too, with a link to MQTT

#### Scenario: Only grid power typed again
- **WHEN** the record was damaged, the installer saved the MQTT section, and opens Measurements to type the grid power topic
- **THEN** the "Power limit received" row is unfolded and the notice names it, before the save

#### Scenario: Answer of the save lost
- **WHEN** the warning is active, the MQTT section is saved, and the answer to the PUT never arrives
- **THEN** both sections still say that their settings were lost, although the warning has ended

#### Scenario: Ordinary save
- **WHEN** the warning was never active and the installer saves either section
- **THEN** the page says nothing about lost settings

### Requirement: The MQTT section says when no measurement is set up
When it opens and no measurement source is selected, the MQTT section SHALL say that no measurement is set up and name "Power limit received" as one to set up if the home automation sends it. When the sources cannot be read, it SHALL NOT say so.

#### Scenario: No topic stored
- **WHEN** the installer opens MQTT and no measurement source is selected, with no warning active
- **THEN** the page says that no measurement is set up, with a link to Measurements

#### Scenario: One topic stored
- **WHEN** the installer opens MQTT and only the grid power topic is stored
- **THEN** the page does not say it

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

### Requirement: The MQTT section shows only the connection
The MQTT section SHALL show the connection status with its state, the last error and the counts of ignored messages, and SHALL link to Measurements for the values. It SHALL read the status when the section opens and refresh it while the section stays visible, at most every 5 s.

#### Scenario: Connection refused
- **WHEN** the status holds the last error `refused_auth`
- **THEN** the page says that the broker refused the user or password

#### Scenario: Values elsewhere
- **WHEN** the installer opens MQTT
- **THEN** no measurement value is shown, and a link opens Measurements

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
Each field of the Measurements, MQTT, Load shedding and Solar sections SHALL have at most one explanation line, of at most 90 characters, in English and in French. The line SHALL say what to know to type the right value without Internet; the rest SHALL be in the help. Live values, states, warnings before a save, refusals, notices and lost settings SHALL stay whole.

#### Scenario: Measurements without help
- **WHEN** the installer opens Measurements without Internet
- **THEN** grid power says W or VA and not kW, car included, positive when taken from the grid; each current says A, car included; the voltage says V, optional, what the charger receives, for example 230 or 240 and not 120 or 400

#### Scenario: Received limit without help
- **WHEN** the installer unfolds "Power limit received" without Internet
- **THEN** with MQTT, its line says that it is optional, that it takes a topic and not a number, and that the value is in W or VA and sent as a retained message; with HTTP, that it is optional, in W or VA and sent once per change; and "Use retained values" says to leave it off even with a received limit

#### Scenario: Load shedding without help
- **WHEN** the installer turns load shedding on without Internet
- **THEN** each limit has its example and says what it counts, the delay before a value is too old gives its example, the wait says to keep 60 because a shorter one can push the house over the limit, and the choice for a stopped meter says to pause if in doubt

#### Scenario: Save without help
- **WHEN** load shedding is on and the installer opens MQTT or Measurements without Internet
- **THEN** the whole warning is shown before the save

#### Scenario: Solar settings without help
- **WHEN** the installer turns the solar option on without Internet
- **THEN** every line and notice of "The installer configures solar charging" is shown, and each "?" says that the help is on the Internet

### Requirement: Power fields accept W or VA in words
The labels and lines of the fields that take a power SHALL say "W or VA" ("W ou VA" in French), never "W/VA". Displayed values SHALL stay in W. The help of these fields SHALL say that Nova counts 1 VA as 1 W, and why.

#### Scenario: Meter in VA
- **WHEN** the installer of a home whose meter gives VA opens Load shedding
- **THEN** the field is named "Power limit (W or VA)", and the power in use is shown in W

### Requirement: The Nova icon identifies the page
The UI SHALL give the browser the Nova icon, a dark "N" on a lime square, for the tab and for the phone's home screen. The letter SHALL be a drawn shape that depends on no font, the same in every use. Over `http://` the icon SHALL add no request to those the page makes at load. Nova SHALL serve a PNG picture of it at `/apple-touch-icon.png`, opaque and 180 by 180 pixels.

#### Scenario: Icon in the browser tab
- **WHEN** a browser loads the page over `http://`
- **THEN** the page declares the Nova icon inside itself, and the browser requests no icon file from Nova

#### Scenario: Page added to an Android home screen
- **WHEN** the user adds the page to the home screen of an Android phone
- **THEN** the home screen shows the Nova icon, not a letter or a picture made up by the phone

#### Scenario: Icon file for iPhones
- **WHEN** a phone requests `/apple-touch-icon.png`
- **THEN** it gets an opaque PNG of 180 by 180 pixels that shows the same drawing as the tab icon

### Requirement: The page shows the Nova icon while it loads
Until the application is displayed, the page SHALL show the Nova icon in its centre from the first paint and, after 0.5 s, a ring turning around it, in the system's light or dark colours, with no percentage and no text (owner, 2026-12-23). The ring SHALL turn without end and stand still under `prefers-reduced-motion`. The loading screen SHALL have a name for screen readers and SHALL be removed as soon as the application is displayed, without waiting for the first state.

#### Scenario: Fast load
- **WHEN** the application starts within 0.5 s
- **THEN** the icon is shown at once and the ring is never visible

#### Scenario: Slow load
- **WHEN** the application script takes 2 s to arrive
- **THEN** the icon is visible in the centre from the first paint, with the turning ring from 0.5 s, until the application is displayed

#### Scenario: Unreachable charger after the page loaded
- **WHEN** the application starts and no state can be read
- **THEN** the loading screen is gone and the application shows its own connection message

#### Scenario: Reduced motion while loading
- **WHEN** the system asks for reduced motion and the page is loading
- **THEN** the icon is shown and its ring does not turn

#### Scenario: Script missing or failing at start
- **WHEN** the application script cannot be loaded, or stops with an error before the application is displayed
- **THEN** the icon and its turning ring stay, with no other text

#### Scenario: Browser without JavaScript
- **WHEN** JavaScript is disabled
- **THEN** only the message that Nova needs JavaScript is shown, without the loading screen

### Requirement: The page installs as an application over https
Opened over `https://`, the page SHALL link a web app manifest served by Nova, requested with the cookies of its site. The manifest SHALL name the application, start at `/`, cover the whole host, ask for a window of its own (`standalone`) and give an opaque icon of 512 by 512 pixels whose letter stays whole when a phone crops it to a circle. Opened over `http://`, the page SHALL NOT link or request the manifest.

#### Scenario: Installed on Android
- **WHEN** the user installs the page from Chrome on Android, opened over https with a valid certificate
- **THEN** the home screen shows the Nova icon without a browser badge, and the application opens without a browser bar and shows live values

#### Scenario: Page opened over http
- **WHEN** the page is opened over `http://`
- **THEN** it has no manifest link, and the browser requests no manifest

#### Scenario: Proxy with a login page
- **WHEN** the page is opened over https through a proxy that asks for a login cookie, and the user is logged in
- **THEN** the manifest and its icon are read, and the browser finds the page installable

#### Scenario: Icon cropped to a circle
- **WHEN** the icon is cropped to the circle that the manifest rules guarantee (a radius of 40 % of its side)
- **THEN** the whole letter is visible on the lime background

### Requirement: Settings offers the installation on a phone
On a phone or a tablet, over https and outside the installed application, Settings SHALL offer the button "Install on my phone" (in French "Installer sur mon téléphone"). On Android the button SHALL exist only while the browser offers the installation, and SHALL open the browser's own installation window. On an iPhone or an iPad it SHALL open a window that says how to add the page to the home screen.

#### Scenario: Android offers the installation
- **WHEN** Chrome on Android offers the installation and the user presses the button
- **THEN** Chrome's installation window opens, and the button disappears whatever the answer

#### Scenario: Already installed
- **WHEN** the page is opened in the installed application, or in a browser that does not offer the installation
- **THEN** Settings shows no install button

#### Scenario: iPhone over https
- **WHEN** the user presses the button on an iPhone
- **THEN** a window says to use "Add to Home Screen" in the Share menu, and closing it returns the focus to the button

### Requirement: The installation is offered nowhere else
The install button and any mention of the installation SHALL be absent from the page over `http://`, on a computer and in the installed application.

#### Scenario: Settings over http
- **WHEN** Settings is opened over `http://` on a phone
- **THEN** it shows no install button and no text about the installation

#### Scenario: Computer over https
- **WHEN** Settings is opened over https on a computer
- **THEN** it shows no install button, and the browser's own install command is not blocked

### Requirement: The page works behind a proxy with a login page
The page SHALL send the cookies of its own site with every request to Nova, so that a proxy that asks for a login lets them pass. Nova SHALL NOT use them. Over https, while the connection is lost or beside a command that got no answer from Nova, the page SHALL offer a button that reloads it, and SHALL NOT reload by itself for that reason.

#### Scenario: Command through a login proxy
- **WHEN** the user is logged in to the proxy and changes the mode
- **THEN** the request carries the proxy's cookie and reaches Nova

#### Scenario: Login expired
- **WHEN** the proxy's login expires and the stream is refused
- **THEN** the page shows the connection as lost with "Reload the page", and pressing it loads the page again, where the proxy asks for the login

#### Scenario: Login expired while the stream stays open
- **WHEN** the proxy's login expires, the live values still arrive and the user sends a command over https
- **THEN** the command is shown as failed with "Reload the page" beside it, and it is not sent again by itself

#### Scenario: Connection lost over http
- **WHEN** the connection is lost on a page opened over `http://`
- **THEN** the message has no reload button

#### Scenario: Token stays out of cookies
- **WHEN** the installer logs in and saves a setting over https
- **THEN** no cookie, storage area or address contains the token or the password

### Requirement: The installer session is locked from any page
While an installer session is open, the header of every page SHALL offer the Lock action as one padlock button, also when the connection to Nova is lost. It SHALL NOT be shown during the first setup or a firmware upload.

#### Scenario: Lock from any page
- **WHEN** the installer is logged in and presses the padlock on the Measurements page
- **THEN** the session ends, the page asks for the PIN, and the padlock is gone

#### Scenario: No padlock without a session
- **WHEN** nobody is logged in as installer
- **THEN** the header has no padlock

### Requirement: The Wi-Fi step of the setup can be skipped
The Wi-Fi step SHALL offer to skip it, because a charger can be used through its own access point alone. Skipping SHALL store nothing and open the normal pages, where the Wi-Fi section and "Continue setup" stay available.

#### Scenario: Wi-Fi step skipped
- **WHEN** an installer opens a commissioned unit with no stored Wi-Fi network through its access point, and presses "Skip this step"
- **THEN** the normal pages open, with Pause and the modes

#### Scenario: Setup asked for again
- **WHEN** the Wi-Fi step was skipped, the session is locked, and the installer presses "Continue setup" and logs in
- **THEN** the Wi-Fi step is shown

### Requirement: Compact production styles
The production UI SHALL minify component styles together and bundle them in app.js with deterministic, distinct scopes. The local console SHALL remain available offline.

#### Scenario: Repeat build
- **WHEN** the same sources are built in different checkout paths
- **THEN** the generated assets match and no separate CSS request is needed

#### Scenario: Invalid packaging
- **WHEN** the expected stylesheet is missing
- **THEN** the production build fails

### Requirement: Review embedded size changes
CI SHALL report the base and proposed compressed UI sizes, signed change and remaining budget in bytes for pull requests using the firmware gzip algorithm.

#### Scenario: PR with a baseline
- **WHEN** a pull request changes the embedded UI
- **THEN** its job summary compares both totals including every embedded file

#### Scenario: No baseline
- **WHEN** the base revision contains no UI
- **THEN** the report identifies the missing comparison and the size gate still applies

### Requirement: Solar charging is an option
Solar charging SHALL be an option that the installer turns on, off by default. While it is off, the Solar section SHALL show only the switch with its explanation and keep the stored settings, and the Charging screen SHALL NOT offer mode Solar unless it is the mode in force.

#### Scenario: Option off
- **WHEN** the installer opens the Solar section with the option off
- **THEN** only the switch and its explanation are shown

#### Scenario: Mode offered
- **WHEN** a state arrives with `solar.enabled` true
- **THEN** the Charging screen offers Normal, Solar and Off without a reload

#### Scenario: Turned off in mode Solar
- **WHEN** the installer saves the option off and the answer is 409 `solar_mode_active`
- **THEN** the page says to choose Normal or Off on the Charging screen first

### Requirement: The installer configures solar charging
While the option is on, the Solar section SHALL offer the reference, accepted grid power, hold time, home battery and the refresh delay, each with one short line and a "?" help. It SHALL say that load shedding shares the refresh delay and reacts later to a dead meter when it is longer, SHALL hide the battery with the reference solar power for the car and accepted grid power with battery first, and SHALL say which measurement is missing, with a link to where it is set.

#### Scenario: Battery first
- **WHEN** the installer chooses battery first
- **THEN** accepted grid power is not shown, and the page says that Nova leaves about 200 W to the grid so that the battery keeps priority

#### Scenario: Battery power missing
- **WHEN** car first is chosen and the battery power is not configured
- **THEN** a notice says that the battery power is needed and links to where it is set

#### Scenario: Solar power for the car
- **WHEN** the installer chooses this reference
- **THEN** its line says that Nova uses the value as it is, without subtracting the house, and the battery choice is not shown

#### Scenario: Accepted grid power enough to charge alone
- **WHEN** the accepted grid power is at least 6 A of the configured phases
- **THEN** the page says that the car can then charge at 6 A without any sun, at night too

#### Scenario: What accepted grid power does
- **WHEN** the installer reads the line of accepted grid power
- **THEN** it says that Nova buys it only to reach the 6 A that a car needs, and that above it the car takes the sun alone

#### Scenario: Three-phase charger
- **WHEN** the installer phase count is 3
- **THEN** the page says that charging starts at about 4,100 W of surplus, also for a car that uses one phase

#### Scenario: Panels that never export
- **WHEN** the reference is the grid surplus
- **THEN** its line says that Nova follows what the meter shows going to the grid, and its help says that with panels limited to zero export a home automation must work out the spare power, with a link to the guide

### Requirement: The Solar section shows the meter in words
While the option is on, the Solar section SHALL show the live value of each input it uses as a sentence, naming the direction of the grid and battery power, and how to check them, so that a reversed sign is seen.

#### Scenario: Exporting
- **WHEN** `solar.grid_power_w` is -1200
- **THEN** the page says "Right now: 1,200 W go to the grid", and tells to compare it with the meter

#### Scenario: Battery charging
- **WHEN** `solar.battery_power_w` is -800
- **THEN** the page says that the battery is charging with 800 W

#### Scenario: No value
- **WHEN** `solar.grid_power_w` is null
- **THEN** the page says that no recent value arrives and links to where the measurement is set

### Requirement: Battery power is shown with its direction
The Measurements page SHALL have the rows "Battery power" and "Solar power for the car", with the topics and readings of the installer measurements resource. The battery power row SHALL say in words whether the battery supplies power or charges, with the power as a positive number in W.

#### Scenario: Battery that charges
- **WHEN** the battery power reading is -800000 mW
- **THEN** the row says that the battery is charging with 800 W, with no minus sign

### Requirement: Saving MQTT or measurement settings warns in mode Solar
While the sun decides, in mode Solar or Scheduled, the MQTT section and the Measurements section SHALL each warn, before saving, that the solar charge drops to 6 A, then pauses after the hold time if no new meter value arrives. The warning of load shedding SHALL stay beside it while load shedding is on.

#### Scenario: Save in mode Solar
- **WHEN** the mode is Solar, load shedding is off and the installer opens the MQTT or the Measurements section
- **THEN** the solar warning is shown beside the save button, and the one of load shedding is not

#### Scenario: Save in a slot
- **WHEN** the mode is Scheduled with the sun option on, and the installer opens the MQTT section during a slot whose goal is not reached
- **THEN** the solar warning is not shown; it is once the goal is reached and the sun decides

### Requirement: Texts too long together are explained
When a save of the MQTT or the Measurements section is answered 422 `texts_too_long`, the page SHALL say that the texts of both pages are too long together and how many characters to remove, with every input kept and no single field marked as wrong.

#### Scenario: Topics too long
- **WHEN** a save of Measurements is answered `texts_too_long` with `over_bytes` 12
- **THEN** the page says to shorten the topics, or the texts of the MQTT page, by 12 characters, and every row keeps its input

### Requirement: The Charging screen says what the sun allows
While the sun decides, in mode Solar or Scheduled, the banner SHALL say in plain words what decides the current when solar binds: following the surplus, holding 6 A with the time left, waiting for enough sun, or no recent meter value with its reason. When another cap or pause decides, the banner SHALL name that one. The details SHALL list the solar cap.

#### Scenario: Hold
- **WHEN** `solar.state` is `holding` with `hold_left_ms` 240000 and solar binds
- **THEN** the banner says that there is not enough sun, and that charging goes on at 6 A for 4:00 more, then pauses

#### Scenario: Waiting
- **WHEN** `solar.state` is `waiting` and `binding` is `solar`
- **THEN** the banner says that the car is not charging, that Nova starts by itself when there is enough sun, and that Boost charges now; it does not say "below minimum current"

#### Scenario: Paused by the user in mode Solar
- **WHEN** the mode is Solar and the status is a user pause
- **THEN** the banner says that the charge is paused until a resume, and offers Resume

#### Scenario: Resume without sun
- **WHEN** the user presses Resume in mode Solar and only the sun is missing
- **THEN** no error is shown, and the banner says that charging starts by itself when there is enough sun

#### Scenario: No recent value
- **WHEN** `solar.state` is `no_data` with reason `input_stale`
- **THEN** the banner says that no recent value has arrived and, while `hold_left_ms` is present, that charging goes on at 6 A and pauses in that time, else that charging is paused

#### Scenario: Smallest phone
- **WHEN** each of these banners is shown at 360×640 in French with three modes
- **THEN** the screen does not scroll

#### Scenario: Outside the slots
- **WHEN** the mode is Scheduled, the goal is not reached, the sun decides and there is not enough of it
- **THEN** the banner says that charging starts with the sun or at the next slot, with its time

### Requirement: Solar texts are written for non-technical users
Every solar text of the UI SHALL use everyday words and no protocol term, in English and French, and SHALL say "firmware" in French.

#### Scenario: Review
- **WHEN** the solar texts are reviewed by a reader without technical background
- **THEN** each is understood without a glossary

### Requirement: The session limit is set from the limit dialog
The limit control SHALL offer, beside permanent and temporary, a limit for this charge: a time or an energy, and a state of charge or a range, each of these two only while its value is available. For a time or an energy it SHALL say that it counts from now, or from plug-in when no vehicle is connected. It SHALL need no clock and no installer session. While a limit is in force it SHALL offer to remove it.

#### Scenario: Two hours
- **WHEN** the user chooses this charge, a time of 2 h, and confirms
- **THEN** the UI sends `duration_s: 7200` and shows the change pending until a state confirms it

#### Scenario: Clock not set
- **WHEN** `clock.state` is `unset`
- **THEN** the limit for this charge can still be set

#### Scenario: Smallest phone
- **WHEN** the dialog is open at 360×640 in French
- **THEN** nothing scrolls sideways and every target is at least 44 px

#### Scenario: Car without a value
- **WHEN** neither the state of charge nor the range is available
- **THEN** the dialog offers a time and an energy only, with no word about the car

#### Scenario: Eighty percent
- **WHEN** the state of charge is available and the user chooses this charge, battery, 80 %, and confirms
- **THEN** the UI sends `soc_pct: 80` and shows the change pending until a state confirms it

#### Scenario: Value lost while a limit is in force
- **WHEN** a limit of 80 % is in force and the state of charge is not available
- **THEN** the dialog shows the limit and offers to remove it, and offers no new limit by state of charge

#### Scenario: Lower target than the one reached
- **WHEN** a limit of 80 % is reached and the user confirms 70 %
- **THEN** the change is shown as done, and the screen still says that the charge stopped at 80 %

#### Scenario: Car that stops first
- **WHEN** the car's own limit is 80 % and the user chooses 90 %
- **THEN** one line says that the car stops at 80 %

### Requirement: One control sets every value of a limit
The current, the duration and the energy of a limit, the goal of the schedule and the duration of a Boost SHALL be set with the same control: the value in large, − and + for one fine step (1 A, 5 min, 1 kWh), and a slider. The slider of a duration, 5 min (Boost: 15 min) to 24 h, SHALL have its positions closer together in time for short durations than for long ones; the one of an energy, 1 to 200 kWh, SHALL have one every 5 kWh. A value set elsewhere SHALL be shown as it is.

#### Scenario: Long duration in one gesture
- **WHEN** the user moves the slider of a duration from one end to the other
- **THEN** it goes from 5 min to 24 h, by 5 min at the start and by 4 h at the end

#### Scenario: Fine step
- **WHEN** the duration shows 2 h and the user presses +
- **THEN** it shows 2 h 05

#### Scenario: Value set elsewhere
- **WHEN** the session limit in force is 7000 Wh and the dialog opens on this charge
- **THEN** it shows 7 kWh, and the slider stands at its 5 kWh position

#### Scenario: Temporary limit
- **WHEN** the user chooses temporary at 360×640 in French
- **THEN** the current and the duration are set with this control, one above the other, and nothing scrolls sideways

#### Scenario: Duration of a Boost
- **WHEN** the user chooses a Boost for a duration and moves the slider from one end to the other
- **THEN** it goes from 15 min to 24 h, and − is not offered at 15 min

### Requirement: The Charge screen follows the session limit
While a limit is in force the Charge screen SHALL show what is used and what is left, in kWh or in hours and minutes; for a state of charge or a range it SHALL show the present value and the target. Once it is reached the banner SHALL say so in plain words, with the value, and SHALL NOT show a fault or a gate name.

#### Scenario: In progress
- **WHEN** `session_limit` is {"target_wh": 10000, "used_wh": 4200, "reached": false}
- **THEN** the screen shows 4.2 of 10 kWh

#### Scenario: Reached
- **WHEN** `reached` is true, with a target of 7200 s
- **THEN** the banner says that the charge stopped after 2 h as asked, and that unplugging the car removes the limit

#### Scenario: Set before plug-in
- **WHEN** a limit in time or energy is in force and no vehicle is connected
- **THEN** the screen says that it counts from plug-in

#### Scenario: No scrolling
- **WHEN** a limit is in progress or reached at 360×640 in French with every warning
- **THEN** the screen does not scroll

#### Scenario: State of charge
- **WHEN** a limit of 80 % is in force and the state of charge is 62 %
- **THEN** the screen shows 62 of 80 %

#### Scenario: State of charge lost
- **WHEN** a limit of 80 % is in force and the state of charge is not available
- **THEN** the screen shows the target of 80 % and no present value, and no warning

#### Scenario: Waiting for a new value
- **WHEN** a limit of 80 % is in force and not reached, the state of charge shown is 85 %, and no other reason holds the banner
- **THEN** one short line says that Nova waits for a new value from the car

#### Scenario: Eighty percent reached
- **WHEN** `reached` is true with a target of 80 %
- **THEN** the banner says that the charge stopped at 80 % as asked

### Requirement: The session limit has a help text
The limit for this charge SHALL have one help text, in English and French, that says what counts, what ends the limit, and that the car may stop earlier by itself.

#### Scenario: Help
- **WHEN** the user presses "?" beside the limit for this charge with the UI in French
- **THEN** a window shows the French text of that topic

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

### Requirement: The Schedule page edits slots in plain words
The page SHALL edit up to 6 slots with days, start and end, and say when a slot ends the next day. It SHALL offer the goal in kWh, set with the control of the limit dialog, and the sun option only while solar charging is on. It SHALL use the shared form, save and leave rules of the other settings pages.

#### Scenario: Overnight slot
- **WHEN** the user types 22:00 and 06:00
- **THEN** the slot says that it ends the next day

#### Scenario: Slot without a day
- **WHEN** the user removes the last day of a slot
- **THEN** the page says to choose a day, and Save is not offered

#### Scenario: Smallest phone
- **WHEN** the page is shown with 6 slots at 360×640 in French
- **THEN** nothing scrolls sideways and every target is at least 44 px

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

### Requirement: Boost is one tap away when it helps
In modes Solar and Scheduled the Charge screen SHALL offer Boost beside the main action, for a duration or until unplugged, and one line: charge now, without waiting for the sun or the hours. While one runs it SHALL show the time left, or that it lasts until unplug, and "Stop the Boost". While a session limit is reached, the choice SHALL say that the charge goes on without that limit. It SHALL NOT be offered in modes Normal and Off.

#### Scenario: Start
- **WHEN** the user chooses Boost, then 2 h
- **THEN** the UI sends `duration_s: 7200` and shows the change pending until a state confirms it

#### Scenario: Running
- **WHEN** `boost` is {"left_s": 5400}
- **THEN** the screen shows "1 h 30 left" and offers to stop the Boost

#### Scenario: Choice with a session limit reached
- **WHEN** the session limit is reached in mode Solar, no Boost runs, and the user opens the Boost choice
- **THEN** it says "charge now, without the session limit"

#### Scenario: Session limit reached during a Boost
- **WHEN** a Boost runs and the closed gates are only `session_limit`
- **THEN** the screen shows the time left of the Boost, says that the session limit is reached, and offers "Resume without limit"

#### Scenario: Smallest phone
- **WHEN** Boost, the main action and four modes are shown at 360×640 in French with every warning
- **THEN** the screen does not scroll

### Requirement: The Charge screen says what the schedule decides
In mode Scheduled the banner SHALL say in plain words what decides: charging until the end of the slot, waiting for the next slot with its day and time, goal reached with its value, or time unknown. With the goal reached it SHALL announce no slot. When the sun decides, the texts of mode Solar SHALL apply. When another cap or pause decides, the banner SHALL name that one.

#### Scenario: Waiting
- **WHEN** `in_slot` is false and the closed gates are only `schedule`
- **THEN** the banner says that charging starts at 22:00, that Boost charges now, and does not name a gate

#### Scenario: Tomorrow or later
- **WHEN** `next_minute` is more than 1440 above `now_minute`
- **THEN** the banner gives its day

#### Scenario: Slot in the repeated hour
- **WHEN** `now_minute` is 8815, `next_minute` is 8770 and `in_slot` is false
- **THEN** the banner says that charging starts at 02:10, without a day

#### Scenario: Time unknown
- **WHEN** `in_slot` is null and the closed gates are only `schedule`
- **THEN** the banner says that the charger does not know the time yet, and that Boost charges now

#### Scenario: Goal reached
- **WHEN** `goal_reached` is true in mode Scheduled and the charge is paused for the schedule
- **THEN** the banner says that the goal of 15 kWh is reached, and gives no time of a next slot

#### Scenario: Goal reached and the sun decides
- **WHEN** `goal_reached` is true in mode Scheduled and `solar.state` is `waiting`, `in_slot` true or false
- **THEN** the banner says that the goal is reached and that only the sun can go on charging, and gives no time of a next slot

### Requirement: Schedule and Boost texts are written for non-technical users
Every text of the schedule, the time zone and Boost SHALL exist in English and French, use the reader's words, and leave the detail to one "?" help each for the schedule, the goal, the time zone and Boost, and to the guides.

#### Scenario: Help
- **WHEN** the user presses "?" beside Boost with the UI in French
- **THEN** a window says that a Boost respects the current limit and load shedding, and ends at its time, or when the car is unplugged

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

### Requirement: The MQTT section offers Home Assistant and commands
The MQTT section SHALL offer two checkboxes, "Home Assistant" and "Accept commands", with the stored values. Beside the second it SHALL say that anyone who can publish on the broker will be able to control the charge. Saving SHALL send each option only when the installer changed it on this page.

#### Scenario: Turned on
- **WHEN** the installer checks "Home Assistant" and saves
- **THEN** the option is stored with the other connection settings, without a restart

#### Scenario: Page left open
- **WHEN** "Accept commands" is turned off elsewhere, and a page opened before that saves another field
- **THEN** "Accept commands" stays off

#### Scenario: First visit
- **WHEN** the installer opens the MQTT section of a unit that never used them
- **THEN** both are unchecked

#### Scenario: French
- **WHEN** the page is in French
- **THEN** both labels and the text about the broker are in French

### Requirement: The MQTT section warns before Home Assistant is lost with MQTT
When the stored option "Home Assistant" is on and the installer unchecks MQTT, the MQTT section SHALL say, before saving, that the entities stay in Home Assistant as unavailable, and that unchecking "Home Assistant" first removes them.

#### Scenario: MQTT unchecked
- **WHEN** "Home Assistant" is stored on and the installer unchecks MQTT
- **THEN** the text is shown beside the save button

#### Scenario: Option never used
- **WHEN** "Home Assistant" is stored off and the installer unchecks MQTT
- **THEN** no such text is shown

### Requirement: The MQTT section tells when the broker refuses commands
While the status holds `commands_refused`, the MQTT section SHALL say beside the connection status that the broker does not let commands through and that the measurements still work. The text of the last error `refused` SHALL cover a refused topic as well as a refused connection.

#### Scenario: Commands refused
- **WHEN** the status is `connected` with `commands_refused` true
- **THEN** the section shows that text, and the connection reads as connected

#### Scenario: Commands accepted
- **WHEN** `commands_refused` is false
- **THEN** no such text is shown

### Requirement: The Vehicle section sets the sources
The Vehicle section SHALL offer to an installer four independent choices of disabled, MQTT or HTTP, each with its latest value and age or what is wrong in plain words, and one line that says what they are for. It SHALL offer the unit of the range only with a range source. A store refused for a topic SHALL be shown on its field. A store while load shedding is on SHALL warn as one of the measurement settings does, unless no measurement comes over MQTT.

#### Scenario: Nothing set
- **WHEN** the installer opens the section with no source set
- **THEN** four disabled source choices, one line and the help button are shown, and no unit

#### Scenario: Value not readable
- **WHEN** the latest message on the state of charge topic was `unavailable`
- **THEN** its row says that the value received is not a number

#### Scenario: Topic refused by the broker
- **WHEN** the broker refused the range topic
- **THEN** its row says that the broker does not allow this topic

#### Scenario: MQTT off
- **WHEN** a row requires MQTT and MQTT is not set up
- **THEN** the section says so and links to the MQTT section

### Requirement: The Charge screen shows the car's battery
While a vehicle is connected and the state of charge is available, or else the range, the Charge screen SHALL show it in a tile of its own. A value older than 3600 s, or of unknown age, SHALL be marked as old. The details SHALL list the available vehicle values and the age. Without a vehicle source nothing about them SHALL be shown.

#### Scenario: Battery at sixty-two percent
- **WHEN** the state of charge is 62 % and a charge runs
- **THEN** the screen shows 62 %, and the details show 62 % and the measured current

#### Scenario: Old value
- **WHEN** the state of charge arrived 3 h ago
- **THEN** it is marked as old and the details say that it was updated 3 h ago

#### Scenario: Car unplugged
- **WHEN** the state of charge is available and no vehicle is connected
- **THEN** the screen has no tile for the car, and the details still list the state of charge

#### Scenario: No vehicle topic
- **WHEN** `vehicle` is `null`
- **THEN** the screen and the details are those of a unit without vehicle data

#### Scenario: Remaining time not available
- **WHEN** the car's remaining time is `null`, also just after a new state
- **THEN** the details show no remaining time

#### Scenario: Smallest phone
- **WHEN** a vehicle limit is in force or reached at 360×640 in French with every warning
- **THEN** the screen does not scroll

### Requirement: Vehicle limits use the control of the other limits
A state of charge and a range SHALL be set with the same control as an energy: the value in large, − and + for 1 % or 10 km or mi, and a slider with a position every 5 % or 10 km or mi. A value set elsewhere SHALL be shown as it is.

#### Scenario: Fine step
- **WHEN** the state of charge shows 80 % and the user presses +
- **THEN** it shows 81 %

#### Scenario: Range in miles
- **WHEN** the range is available in miles and the user chooses a range
- **THEN** the control shows miles, from 10 to 1000

### Requirement: The battery slider marks the car's limit
While the state has a car limit of at least 1 %, the slider of a state of charge SHALL mark that value on the thumb's scale, with a label giving it. The mark SHALL NOT bound the choice, take a tap or a focus, or rely on colour alone. The other sliders SHALL have none.

#### Scenario: Car limit marked
- **WHEN** the car's own limit is 87 %
- **THEN** a tick stands between the positions of 85 and 90 %, and a label reads "Car: 87%"

#### Scenario: Mark does not bound the choice
- **WHEN** the car's own limit is 80 % and the user chooses 100 %
- **THEN** Apply sends `soc_pct: 100`

#### Scenario: No mark
- **WHEN** the state has no car limit or one below 1 %, or the user chooses a time, an energy or a range
- **THEN** there is no tick and no label

### Requirement: The update progress is what the charger has received
During an upload the progress SHALL be the part of the image that the charger has received, read from `firmware_update` in the state document 1 s after the previous read ended, each read given 5 s at most, never the part that the browser has handed to its system. A state read that fails or gets no answer SHALL change neither the progress nor the upload, and no state read SHALL start once the upload has ended.

#### Scenario: Browser ahead of the charger
- **WHEN** the browser has handed the whole image to its system and the charger's state reads 400,000 of 1,000,000 B received
- **THEN** the page shows 40 %

#### Scenario: State read fails during an upload
- **WHEN** the page shows 40 % and the next state read fails
- **THEN** the page still shows 40 %, the upload goes on, and a later state that reads 600,000 of 1,000,000 B shows 60 %

#### Scenario: Upload ended
- **WHEN** the charger accepts or refuses the image, or the page stops the upload
- **THEN** no further state read is sent for the progress

### Requirement: Status shows the charger health
Status SHALL show the fault counters and the state of each safety check, with no control and no request of its own. A check that is not reported SHALL say so. While the link is not up or the state is outdated, the panel SHALL say that these are the last known values.

#### Scenario: Counters
- **WHEN** the health holds 0 GFCI trips, 14 missing grounds and 0 stuck relays
- **THEN** Status shows the three counts with their names

#### Scenario: Controller lost
- **WHEN** the link goes down after the health was read
- **THEN** the panel keeps the values and says that they are the last known ones

#### Scenario: GFCI self-test off
- **WHEN** only the GFCI self-test is off
- **THEN** Status shows it as off, in a neutral style, and no warning badge appears

#### Scenario: Ground check off
- **WHEN** the ground check is off
- **THEN** a warning badge opens a detail that leads to the health panel, where the check is emphasised

### Requirement: The Charge screen explains a thermal reduction
While `limits.temperature_ma` is not null, the Charge screen SHALL say that the charger is hot, with the current applied, in place of the binding limit; a fault or a reached limit SHALL be shown instead of it. A message of the schedule, load shedding or the sun SHALL follow in the same banner. The status block SHALL have the warning colour, and the reduction SHALL NOT be counted again among the other notices. The layout rules of the Charge screen SHALL hold.

#### Scenario: Charging hot
- **WHEN** the charger charges with `limits.temperature_ma` 12000 and `permitted_ma` 20000
- **THEN** the screen says that the current is lowered to 12 A because the charger is hot, in the warning colour, and announces no other notice

#### Scenario: Hot during load shedding
- **WHEN** load shedding sets the permitted current to 10 A and the controller applies 6 A because of its temperature
- **THEN** the banner says first that the charger is hot, with 6 A, then what load shedding says, with 10 A

#### Scenario: Hot while following the sun
- **WHEN** the sun sets the permitted current to 10 A and the controller applies 6 A because of its temperature
- **THEN** the banner says first that the charger is hot, with 6 A, then that the charge follows the sun, up to 10 A

#### Scenario: Smallest phone
- **WHEN** this is shown at 360×640 in French with every warning, with or without a load shedding or solar message
- **THEN** the screen fits without scrolling

### Requirement: Controller faults have a name
The UI SHALL name each fault state of the controller in French and in English, with its number. An unknown number SHALL still be shown.

#### Scenario: Cable fault
- **WHEN** the fault state is 16
- **THEN** the UI says that no cable rating was found, with code 16

#### Scenario: Unknown fault
- **WHEN** the fault state is 13
- **THEN** the UI shows an unknown controller fault with code 13

### Requirement: The status block shows the progress of the charge
While a vehicle is connected and the state is live, the status block of the Charge screen SHALL fill from its start edge, in proportion to the first of:

1. with a range limit, the range over its target, or nothing while the range is not available;
2. the state of charge of the car;
3. what a time or energy limit has used, over its target.

Otherwise the block SHALL be a plain colour. With a state of charge and a limit on it, a dashed line SHALL mark the target.

#### Scenario: Battery with a limit
- **WHEN** a charge runs, the state of charge is 62 % and a limit of 80 % is in force
- **THEN** the block is filled to 62 %, a dashed line is at 80 %, and the screen shows 62 of 80 % in words

#### Scenario: Battery without a limit
- **WHEN** a charge runs, the state of charge is 62 % and no limit is in force
- **THEN** the block is filled to 62 % and has no dashed line

#### Scenario: Battery and an energy limit
- **WHEN** the state of charge is 62 % and `session_limit` is {"target_wh": 10000, "used_wh": 4200, "reached": false}
- **THEN** the block is filled to 62 % and has no dashed line

#### Scenario: Energy limit without a battery value
- **WHEN** no state of charge is available and `session_limit` is {"target_wh": 10000, "used_wh": 4200, "reached": false}
- **THEN** the block is filled to 42 %

#### Scenario: Range limit
- **WHEN** a range limit of 300 km is in force, the range is 240 km and the state of charge is 62 %
- **THEN** the block is filled to 80 %

#### Scenario: Nothing to follow
- **WHEN** a charge runs with no vehicle value and no limit, or with only a range and no range limit
- **THEN** the block is a plain colour

#### Scenario: Battery value lost
- **WHEN** a limit of 80 % is in force and the state of charge is not available
- **THEN** the block is a plain colour with no dashed line

#### Scenario: Range value lost
- **WHEN** a range limit of 300 km is in force, the range is not available and the state of charge is 62 %
- **THEN** the block is a plain colour

#### Scenario: Battery above its limit
- **WHEN** the state of charge is 85 %, a limit of 80 % is in force and it is not reached
- **THEN** the block is filled to 85 %, with the dashed line at 80 %

#### Scenario: Old battery value
- **WHEN** the state of charge arrived more than 3600 s ago
- **THEN** the block is still filled to it, and the value in words is marked as old

#### Scenario: Unplugged
- **WHEN** no vehicle is connected and a limit is in force or a state of charge is available
- **THEN** the block is a plain colour

#### Scenario: Connection or controller lost
- **WHEN** the browser lost Nova, or the controller link is down, or Nova is stalled
- **THEN** the block shows no progress and no dashed line

### Requirement: The gauge stays readable and exact
The fill of the status block SHALL stay between 0 and 100 %. Every value it draws SHALL also be on the screen in words. Text over the full part, the empty part and the icon SHALL keep a contrast of at least 4.5:1 in the light and dark themes. An old power SHALL keep the text colour of the block, marked by its underline and its age.

#### Scenario: Value above the target
- **WHEN** a range limit of 300 km is in force and the range is 312 km
- **THEN** the block is full and nothing goes past its edge

#### Scenario: Limit at one hundred percent
- **WHEN** a limit of 100 % is in force
- **THEN** the dashed line is inside the block, and the page does not scroll sideways

#### Scenario: Power over the edge of the fill
- **WHEN** the power is written partly over the full part and partly over the empty part, in the dark theme
- **THEN** both parts of the text keep a contrast of at least 4.5:1

#### Scenario: Old power during a charge
- **WHEN** a charge runs and the power is stale, in the dark theme
- **THEN** the power keeps a contrast of at least 4.5:1 and its age is shown

### Requirement: The status block shows the state at a glance
The status block SHALL carry one large icon, whole inside the block, behind its text and hidden from screen readers. It SHALL be the first that applies of:

1. charger data missing, without a live state;
2. fault;
3. unless charging: unplugged; limit reached; paused by somebody, disabled or mode Off; waiting for the schedule alone;
4. what sets the current: load shedding, Boost, sun;
5. the status: paused, charging, plugged in.

An unknown vehicle presence SHALL NOT count as unplugged.

#### Scenario: Waiting for the sun
- **WHEN** a plugged car waits for the sun in mode Solar and nothing else hinders the charge
- **THEN** the block shows the sun icon in the informational colour

#### Scenario: Unplugged in mode Solar
- **WHEN** no vehicle is connected in mode Solar and there is no fault
- **THEN** the block shows the unplugged icon in the neutral colour

#### Scenario: Mode Off while charging
- **WHEN** the mode is Off and the status is still charging
- **THEN** the block shows the charging icon in the accent colour

#### Scenario: Reduced by load shedding
- **WHEN** a charge runs and load shedding sets the current
- **THEN** the block shows the load shedding icon in the warning colour

#### Scenario: Fault while unplugged
- **WHEN** the controller reports a fault and no vehicle is connected
- **THEN** the block shows the fault icon in red

#### Scenario: Controller lost
- **WHEN** the state reports `link: down`
- **THEN** the block shows the icon of missing data, whatever the last status was

#### Scenario: Shortest block
- **WHEN** the UI shows "connecting to the controller" at 360×640
- **THEN** nothing of the icon is outside the block, and the text stays readable

### Requirement: The status block takes the colour of the state
With a live state the status block SHALL be red for a fault (status `fault` or closed gate `controller_fault`), else neutral when unplugged, else in the warning colour while something hinders the charge (the cable, load shedding, a missing solar value, a schedule turned off, another closed gate), else accent while charging, neutral in mode Off, and informational otherwise.

#### Scenario: Charging with a warning
- **WHEN** a charge runs and the cable limits the current
- **THEN** the block has the warning colour, in its full part and in its empty part

#### Scenario: Lasting notice during a charge
- **WHEN** a charge runs with nothing in its way and the state has the warning `ap_password_default`
- **THEN** the status block has the accent colour and the banner keeps the warning colour

#### Scenario: Paused by the user
- **WHEN** a plugged car is paused by the user and nothing else hinders the charge
- **THEN** the block has the informational colour

#### Scenario: Unplugged with a warning
- **WHEN** no vehicle is connected and the banner has the level warning
- **THEN** the status block is neutral and the banner keeps the warning colour

### Requirement: The status block has a colour without a live state
Without a live state the status block SHALL be red while the controller link is down or unsupported or Nova is stalled, informational while connecting, and neutral with greyed text while the browser has lost Nova or before the first state.

#### Scenario: Browser lost Nova during a charge
- **WHEN** the browser loses Nova and the last state was a charge
- **THEN** the block is neutral, with greyed text and the icon of missing data

### Requirement: The installer can turn the cable detection on or off
The web UI SHALL show an installer the cable detection as the controller reports it. Before turning it on, it SHALL say that it is for a socket with a removable cable, and that a charger with an attached cable may refuse to charge. Before turning it off, it SHALL ask to unplug the vehicle, say that a cable rated below the charger's current is no longer protected, and ask for a confirmation. Where it cannot be changed, it SHALL show its state without a control.

#### Scenario: Turn on
- **WHEN** the installer turns the detection on
- **THEN** the page shows it on only after the controller's value was read back

#### Scenario: Vehicle connected
- **WHEN** a vehicle is connected
- **THEN** the page asks to unplug it and sends nothing

#### Scenario: Refused by the controller
- **WHEN** the response is 409 `command_refused`
- **THEN** the page says that the controller refused the change and shows the value unchanged

#### Scenario: Outcome unknown
- **WHEN** the response is 504 `outcome_unknown`
- **THEN** the page says that the change is not confirmed, reads the resource again and shows the value it holds

#### Scenario: Not changeable
- **WHEN** the resource reports the detection as not changeable
- **THEN** the page says that this controller does not offer the setting, with no control

#### Scenario: State unknown in Off
- **WHEN** the mode is Off and the response is 409 `controller_state_unknown`
- **THEN** the page says to leave Off, wait until the charger is ready and try again

#### Scenario: Turn off
- **WHEN** the installer turns the detection off
- **THEN** the page asks to unplug the vehicle and gives the consequence, and sends nothing before the confirmation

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

### Requirement: Controller settings in the web UI
The web UI SHALL show an installer the settings of the controller, each saved by itself and shown as read back. A setting that this controller lacks SHALL say so and have no control. While a vehicle is connected, the UI SHALL show the values and ask to unplug it. With a stuck relay it SHALL name the breaker instead. It SHALL ask for a confirmation where the API needs one, and send nothing before it.

#### Scenario: Maximum below the installer maximum
- **WHEN** the controller maximum is 24 A and the installer maximum 32 A
- **THEN** the UI says that the controller limits the charge to 24 A

#### Scenario: Maximum above the installer maximum
- **WHEN** the controller maximum is 32 A and the installer maximum 16 A
- **THEN** the UI says that the controller may use up to 32 A after a restart, until Nova sets the current

#### Scenario: Hardware maximum never set
- **WHEN** the hardware maximum is changeable
- **THEN** the UI asks for the rating of the charger's hardware, not of the circuit, and says that it can never be changed again, before asking for the confirmation

#### Scenario: Hardware maximum not changeable
- **WHEN** the hardware maximum is not changeable
- **THEN** the UI shows its value, or that it is unknown, without a control, and does not say that it was set

#### Scenario: Service level outside Off
- **WHEN** the mode is not Off
- **THEN** the UI says to choose Off before changing the service level, and offers no control for it

#### Scenario: Level that brings a higher maximum
- **WHEN** the mode is Off and, after a level change, the controller maximum is 40 A and the installer maximum 32 A
- **THEN** the UI says to lower the controller maximum before leaving Off

#### Scenario: Calibration
- **WHEN** the installer changes the calibration
- **THEN** the UI says that the energy, load shedding and the over-current check use this value and to check it against a clamp meter, and shows the values read back

#### Scenario: Calibration fields
- **WHEN** the page opens and the controller reads a scale of 220 and an offset of 0 mA
- **THEN** the two fields are filled with 220 and 0

#### Scenario: Calibration unknown
- **WHEN** the calibration is null
- **THEN** the UI says that this controller does not give it, with no control

#### Scenario: Reset of the counters
- **WHEN** the installer resets the fault counters
- **THEN** the UI says that the controller's own energy total is erased too, and that Nova's total is kept, before asking for the confirmation

#### Scenario: Vehicle connected with a stuck relay
- **WHEN** a vehicle is connected and the controller reports 0x08
- **THEN** the UI says to switch the circuit off at the breaker and have the relay checked, and does not ask to unplug: the plug can be live

### Requirement: Safety checks in the web UI
The web UI SHALL offer an installer a switch for each safety check and the boot lock. Before turning one off, it SHALL ask to unplug the vehicle, except for the stuck relay check, whose text starts from the breaker, say what is no longer protected, and ask for a confirmation. The text SHALL hold whether the check has failed or not. Before turning the boot lock on, it SHALL say that after a restart the charger waits for Nova before it charges.

#### Scenario: Ground check off
- **WHEN** the installer turns the ground check off
- **THEN** the UI says that the charger may charge without an earth connection, and sends nothing before the confirmation

#### Scenario: Stuck relay check off
- **WHEN** the installer turns the stuck relay check off
- **THEN** the UI says that, if the relay is stuck, the plug can be live now, even without a vehicle, and that nothing in the charger can cut it; it says to switch the circuit off at the breaker and have the relay checked, and sends nothing before the confirmation

#### Scenario: Temperature or over-current check off
- **WHEN** the installer turns the temperature check or the over-current check off
- **THEN** the UI says that, on some controllers, the other one goes off and on with it, and sends nothing before the confirmation

#### Scenario: Over-current check on while the temperature check is off
- **WHEN** both read off and turning the over-current check on is answered 409 `command_refused`
- **THEN** the UI says to turn the temperature check on first

#### Scenario: Self-test off
- **WHEN** the installer turns the GFCI self-test off
- **THEN** the UI says to do it only if the circuit has its own GFCI and to restart the controller before the next charge, and sends nothing before the confirmation

#### Scenario: Boot lock off
- **WHEN** the installer turns the boot lock off
- **THEN** the UI says that, after a restart, the charger may start a charge by itself, even in Off or paused, at its own maximum, until Nova takes over, and sends nothing before the confirmation

#### Scenario: Boot lock off refused at start
- **WHEN** the mode is not Off and turning the boot lock off is answered 409 `controller_state_unknown`
- **THEN** the UI says to choose Off first

#### Scenario: Refused although in Off
- **WHEN** the mode is Off and setting the service level or turning the boot lock off is answered 409 `controller_state_unknown`
- **THEN** the UI says to clear the timer set on the charger's own display, if there is one, and to try again

#### Scenario: Temperature check off during an overheating
- **WHEN** the controller reports 0x0A and turning the temperature check off is answered 409 `controller_state_unknown`
- **THEN** the UI says to choose Off, to switch the charger off and on at the breaker, and to try again

#### Scenario: Check turned on
- **WHEN** the installer turns a check on
- **THEN** no confirmation is asked and the check shows on only after it was read back

### Requirement: The web UI asks for a restart of the controller
After the GFCI self-test was turned off, the web UI SHALL always ask to restart the controller before the next charge. After another check was turned off, it SHALL ask for it while the controller still reports a fault or a start that has not ended. The text SHALL lead to "Restart the controller" on the Firmware page. After the stuck relay check was turned off in state 0x08, it SHALL offer no restart, and say only to switch the circuit off at the breaker and to have the relay checked.

#### Scenario: Self-test turned off without a fault
- **WHEN** the self-test was turned off and reads off, and the controller reports state 0x01
- **THEN** the UI asks to restart the controller before the next charge

#### Scenario: Controller still blocked
- **WHEN** the ground check was turned off and the controller still reports state 0x07
- **THEN** the UI asks to restart the controller

#### Scenario: Stuck relay check turned off
- **WHEN** the stuck relay check was turned off and the controller still reports state 0x08
- **THEN** the UI says to switch the circuit off at the breaker and to have the relay checked, with no restart button and no link to one

### Requirement: The restart confirmation says that a stopped charge can resume
Unless the boot lock reads on, the confirmation of the controller restart SHALL say that a charge stopped at the charger's button can start again.

#### Scenario: Charge stopped at the button
- **WHEN** the boot lock is off, or the controller has none, and a user asks for the restart
- **THEN** the confirmation says that a charge stopped at the charger's button can start again

### Requirement: The controller restart is confirmed and followed
The Firmware page SHALL offer the restart of the controller. The UI SHALL send it only after a confirmation, show it in progress for up to 25 s, and say each refusal in plain words: unplug the vehicle, stop the charge, wait, or, for a stuck relay, switch the circuit off at the breaker and have the relay checked. When the link or the state does not allow it, it SHALL say to switch the charger off and on at the breaker. An unknown outcome SHALL be said as such, and never sent again on its own.

#### Scenario: Refused during a charge
- **WHEN** the restart answers 409 `charge_in_progress`
- **THEN** the UI says to pause the charge first

#### Scenario: Refused with a vehicle
- **WHEN** the restart answers 409 `vehicle_connected`
- **THEN** the UI says to unplug the vehicle first

#### Scenario: Stuck relay
- **WHEN** the restart answers 409 `stuck_relay`
- **THEN** the UI says to switch the circuit off at the breaker and to have the relay checked

#### Scenario: Stuck relay with a vehicle
- **WHEN** the controller reports 0x08 and the restart answers 409 `vehicle_connected`, `link_not_ready` or `controller_state_unknown`
- **THEN** the UI says to switch the circuit off at the breaker and to have the relay checked, and does not ask to unplug or to switch the charger back on

#### Scenario: Overheating without a vehicle
- **WHEN** the controller reports 0x0A and the restart answers 409 `link_not_ready` or `controller_state_unknown`
- **THEN** the UI says to switch the charger off and on at the breaker

#### Scenario: Open Firmware page
- **WHEN** Firmware is open and a user without a session confirms the restart
- **THEN** it is sent and no password is asked

#### Scenario: Fault after the restart
- **WHEN** the restart answers 200 and the controller reports a failed start
- **THEN** the UI says that it restarted, and shows the fault

### Requirement: Each controller setting is on the page of its subject
The web UI SHALL show the controller's maximum current, its hardware maximum and the service level on Electrical installation, the safety checks and the fault counters on Safety, the calibration on Energy counter, and the display type on Light and screen. Safety SHALL be listed in Settings.

#### Scenario: Energy counter open
- **WHEN** Energy counter is open and a user without a session opens it
- **THEN** the calibration is shown and can be changed, and no password is asked

#### Scenario: Safety
- **WHEN** a user without a session opens Safety
- **THEN** the login is shown

### Requirement: Opening Energy counter says what it allows
While the switch of Energy counter is off, Access SHALL say that the current calibration can then be changed too, and that wrong values can stop load shedding and the overcurrent check from protecting the installation.

#### Scenario: Energy counter switched off
- **WHEN** the installer turns the switch of Energy counter off
- **THEN** its sentence is shown before the save, and nothing is sent

### Requirement: Random start in the Schedule section
While the schedule is on, the Schedule section SHALL offer the random start window in minutes, 0 to 60, 0 meaning off, with one line that says that charging starts up to that much later. "Clear the schedule" SHALL put it back to 0. While a start is delayed, the Charge screen SHALL give the real start time in the banner that waits for the slot, without another text.

#### Scenario: During the delay
- **WHEN** it is 22:05 in a slot from 22:00 and the charge starts at 22:17
- **THEN** the Charge screen says that charging starts at 22:17, and that Boost charges now

#### Scenario: Before the slot
- **WHEN** it is 21:00 and the start of 22:00 is delayed to 22:17
- **THEN** the Charge screen says that charging starts at 22:17

#### Scenario: Window out of range
- **WHEN** the user types 61
- **THEN** the page says which values are possible and nothing is stored

#### Scenario: Schedule cleared
- **WHEN** a window of 30 min is stored and the user clears the schedule
- **THEN** the document sent has `random_start_min` 0

### Requirement: Light settings
The page Light and screen, « Voyant et écran » in French, SHALL offer the brightness and the brightness at rest in %, and the time without a change before rest in whole minutes, each with a slider. It SHALL say that this time also applies to a screen written by Nova, and that the light goes to rest after it and comes back on a change or a fault. A save SHALL NOT ask for a restart.

#### Scenario: Light off at rest
- **WHEN** the user sets the brightness at rest to 0 %
- **THEN** the page says that the light goes off after the delay and comes back on a change or a fault

#### Scenario: Delay in minutes
- **WHEN** the user sets the delay to 5 minutes and saves
- **THEN** the document sent has `rest_delay_s` 300, and a stored delay of 90 s is shown as 2 minutes, without a decimal, and sent back as 90 when it is not touched

#### Scenario: Protected by default
- **WHEN** a user without a session opens Light and screen on a unit where nothing was chosen
- **THEN** the page shows the login, and its entry in the list has the padlock

### Requirement: Screen text setting
The page Light and screen SHALL offer who writes on the charger's two-line screen: the charger itself, Nova in English or Nova in French, whatever the language of the page. It SHALL say, whatever the charger, that this takes a two-line screen and a controller of version 8.2 or later. A save SHALL NOT ask for a restart, and SHALL NOT store what was typed for the light. When Nova writes the screen, the page SHALL offer whether it goes off at rest, on by default.

#### Scenario: Nothing chosen yet
- **WHEN** the installer opens the page on a unit where nothing was chosen
- **THEN** the charger's own text is selected

#### Scenario: Turned on
- **WHEN** the installer chooses French and saves
- **THEN** the document sent is {"display_text": "fr", "off_at_rest": true} and the page does not ask for a restart

#### Scenario: Screen stays lit
- **WHEN** Nova writes the screen, the installer unticks "Turn the screen off at rest" and saves
- **THEN** the document sent has `off_at_rest` false; with the charger's own text this choice is not offered

### Requirement: The maximum currents are set with a slider
The maximum current of the circuit, the controller maximum and the hardware maximum SHALL be set with the usual slider, one position per ampere: the circuit from 6 A to the hardware maximum, the controller from 6 A to the lower of the installer maximum and the hardware maximum, the hardware from the installer maximum to 79 A. A stored value outside these bounds or between two amperes SHALL be shown as it is, but a controller maximum above them at the bound. Nothing SHALL be sent before Save.

#### Scenario: Circuit slider
- **WHEN** the hardware maximum is 32 A
- **THEN** the slider of the circuit ends at 32 A, on the page and in the setup

#### Scenario: Circuit slider without a hardware maximum
- **WHEN** the hardware maximum was never set
- **THEN** the slider of the circuit ends at 80 A, and at 24 A when the charger is at level 1

#### Scenario: Controller slider
- **WHEN** the installer maximum is 40 A and the hardware maximum 32 A
- **THEN** the slider of the controller maximum ends at 32 A

#### Scenario: Controller above its bound
- **WHEN** the controller maximum is 32 A and the installer maximum 16 A
- **THEN** the slider and its figure show 16 A, a notice as visible as the other warnings says that the controller is still at 32 A until Save, nothing is sent, and Save sends 16 A

#### Scenario: Hardware slider
- **WHEN** the hardware maximum was never set and the installer maximum is 32 A
- **THEN** its slider goes from 32 to 79 A, the page says that it was never set, and Save is disabled until the slider or a button was used

#### Scenario: First commissioning
- **WHEN** no installer maximum was ever stored
- **THEN** the slider of the circuit stands at 6 A, and nothing is sent before commissioning is confirmed

### Requirement: The History tab lists the last sessions
The History tab SHALL show the listed sessions, newest first, each with its plug-in date and time in the time zone of the browser, its energy in kWh and its charging time. It SHALL read them when it opens, after a reconnection and when a session ends while it is shown, and never on a timer. It SHALL say that sessions under 0.1 kWh are left out and that the time leaves out the pauses.

#### Scenario: Narrow phone in French
- **WHEN** the tab shows at 320 px wide a session without a date of 12400 Wh and 90000 s
- **THEN** « Date inconnue », « 12,4 kWh » and « 25:00:00 » are shown without horizontal scrolling

#### Scenario: Date in the zone of the browser
- **WHEN** a session started on 3 May at 23:30 UTC and the browser is at UTC+2
- **THEN** its date is 4 May at 01:30

#### Scenario: No session yet
- **WHEN** the history is empty
- **THEN** the tab says that there is no charge yet

#### Scenario: Failed read
- **WHEN** the history cannot be read
- **THEN** the tab says so, and never says that there is no charge

#### Scenario: Session that ends while the tab is shown
- **WHEN** the vehicle is unplugged after 5000 Wh while the tab is open
- **THEN** the session appears at the top without an action of the user

#### Scenario: Next vehicle at once
- **WHEN** the page never saw the session closed, and `session_wh` goes from 5000 to 0
- **THEN** the list is read again

### Requirement: Settings are split into sections
Settings SHALL show Charger status, language and theme first, then Charge (Schedule, Solar, Load shedding, Vehicle), Connections (Network, MQTT, Measurements) and Charger (Electrical installation, Safety once it has a setting, Energy counter, Light and screen, Firmware, Access), then Developer. Every entry SHALL open a page that works: no placeholder.

#### Scenario: No Home Assistant entry
- **WHEN** the user opens Settings
- **THEN** no entry is named Home Assistant, and its option stays on the MQTT page

#### Scenario: Open MQTT
- **WHEN** the installer opens MQTT
- **THEN** the page offers the MQTT settings and the connection status

#### Scenario: Open Measurements
- **WHEN** the installer opens Measurements
- **THEN** the page offers the measurement rows with their sources and values

#### Scenario: Open Load shedding
- **WHEN** the installer opens Load shedding
- **THEN** the page offers the shedding settings and the shedding status

#### Scenario: Open Solar
- **WHEN** the installer opens Solar
- **THEN** the page offers the solar option

#### Scenario: Open Schedule
- **WHEN** the user opens Schedule without an installer session, with the default protection
- **THEN** the page offers the schedule option and no PIN

#### Scenario: No Installer entry
- **WHEN** the user opens Settings
- **THEN** no entry is named Installer, and every setting of the former page is on one page of its subject

#### Scenario: Open Vehicle
- **WHEN** the installer opens Vehicle
- **THEN** the page offers the four sources

#### Scenario: Open Light
- **WHEN** the installer opens Light and screen
- **THEN** the page offers the brightness, the brightness at rest, the delay before rest and the text of the screen

### Requirement: Badge settings on Access
Access SHALL show reader status, the two switches and the badge names with Add and Remove in English and French. Add SHALL ask for a name, then for the badge, show the remaining time and allow cancelling. Enabling remote start SHALL require confirmation that anyone on the local network can start without a badge, and that accepted MQTT commands can do so too.

#### Scenario: Where a start without a badge is possible
- **WHEN** the installer reads the switch of the remote start
- **THEN** its label says that it concerns the web page and MQTT, and a "?" beside it opens a short help on the badges

#### Scenario: Confirm the scope
- **WHEN** the installer turns on remote start and dismisses the warning
- **THEN** the page sends no change

#### Scenario: Already enrolled
- **WHEN** the reader reports a known badge during Add
- **THEN** the page explains that it already exists and adds nothing

#### Scenario: Broken reader
- **WHEN** the reader fails
- **THEN** Access shows the error and still offers to turn protection off

### Requirement: Charge explains access
Charge SHALL explain a badge wait, unknown badge or access error in both languages. While waiting with remote start enabled, a connected vehicle and a mode other than Off, it SHALL offer an explicit Resume without a badge, using the existing Resume action where available. It SHALL preserve the warning when Resume ends a reached limit and SHALL never submit automatically.

#### Scenario: Plain wait
- **WHEN** the car needs permission and remote start is off
- **THEN** Charge asks for a badge and offers no badge-free start

#### Scenario: Wait during a slot
- **WHEN** the car awaits permission in an active slot and remote start is enabled
- **THEN** the user can start it without changing mode or requesting Boost

#### Scenario: Reached limit
- **WHEN** Resume would both grant access and remove a reached limit
- **THEN** the action makes both consequences clear before the user presses it

### Requirement: Wake options on the Vehicle page
The Vehicle page SHALL offer the two wake options and the option of `manual-start`, each as one switch with a short text: the first may help a vehicle that does not start after a pause; the second charges for 30 s at plug-in, also without sun or outside the slots; the third makes the car wait for Start in mode Normal. No text SHALL promise that a vehicle will wake. The switches SHALL NOT depend on MQTT.

#### Scenario: Turned on
- **WHEN** the installer turns a switch on and saves
- **THEN** the page shows it on, and does not ask for a restart

#### Scenario: MQTT not set
- **WHEN** MQTT is not set
- **THEN** the switches can still be changed and saved

### Requirement: The Charge screen tells about the wake
The Charge screen SHALL say that Nova is waking the vehicle while `vehicle_wake` is `waking`, and for `no_answer` that the vehicle asks for no current: it may be full, wait for its own timer, or be asleep. For `short` it SHALL say that a short charge at 8 A runs, in place of what limits the current, and show the permitted current as the allowed maximum.

#### Scenario: During the switch-off
- **WHEN** `vehicle_wake` is "waking" and `vehicle_connected` is null
- **THEN** the screen says that Nova is waking the vehicle, not that it is unplugged, and the pause button stays

#### Scenario: Given up
- **WHEN** `vehicle_wake` is "no_answer"
- **THEN** the screen shows the sentence without calling it a fault

#### Scenario: Short charge
- **WHEN** `vehicle_wake` is "short", the permitted current 8 A and the limit chosen 10 A
- **THEN** the allowed maximum is 8 A, and no banner names another limit

### Requirement: Electrical installation keeps Nova and the controller apart
Electrical installation SHALL group its settings under two headings, those of Nova first, then those of the controller, each with one sentence that says where they are kept.

#### Scenario: Nova and controller apart
- **WHEN** the installer opens Electrical installation
- **THEN** the maximum of the circuit, the nominal voltage and the restart of Nova are under Nova, and the controller maximum, the hardware maximum, the voltage level and the cable detection under the controller

### Requirement: Charger status says that the controller is too old
When the controller reports a version older than 8.2.3, the warnings of Charger status SHALL say so with that version and the one needed, and a help text SHALL say what can go wrong. A version that cannot be read SHALL give no such warning. This warning SHALL NOT change what Nova does.

#### Scenario: Old controller
- **WHEN** the controller reports "7.1.3.EU" and Charger status is opened
- **THEN** the warnings say that the controller 7.1.3.EU is too old and that 8.2.3 or later is needed, with a "?"

#### Scenario: Recent or unreadable version
- **WHEN** the controller reports "8.2.3", "D9.0.0.legacy", "10.0.0" or a text that is no version, or no version is known yet
- **THEN** no such warning is shown

### Requirement: The page does not name an author it cannot know
A user pause SHALL be shown with a neutral text that says that the charge is paused and that Resume starts it: after a restart, nobody may have asked for it.

#### Scenario: Nova restarted during a pause
- **WHEN** the user paused, Nova restarts, and the page is opened again
- **THEN** the page says that the charge is paused and offers Resume, and names neither the user nor the controller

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

### Requirement: HTTP input guidance
Measurements and Vehicle SHALL show the endpoint, field name, unit and latest value or error with age for an HTTP selection. They SHALL explain where to issue the token and that null means unavailable. They SHALL ask for a topic only for MQTT. A row SHALL keep one short line; the rest is in the help. The retained option SHALL be marked as MQTT only. Both languages SHALL distinguish a silent HTTP sender from a disconnected broker.

#### Scenario: An HTTP meter without MQTT
- **WHEN** only HTTP supplies grid power and a report explicitly marks it unavailable
- **THEN** the row says the sender reported no value, shows the age and never asks to enable MQTT or supply a topic

#### Scenario: MQTT chosen without a topic
- **WHEN** the installer chooses MQTT for a row, leaves its topic empty and saves
- **THEN** the row is stored without a source and is shown as disabled

#### Scenario: From MQTT to HTTP
- **WHEN** the installer changes a row from MQTT to HTTP and saves
- **THEN** its topic is removed and no longer shown

#### Scenario: Saved without MQTT
- **WHEN** a save concerns HTTP sources only
- **THEN** the page does not say that Nova reconnects, and says that the values arrive with the next report

#### Scenario: Range changes
- **WHEN** the installer chooses HTTP and miles for range
- **THEN** the field shown is `range_mi` and the saved request includes `range` under `http_inputs` with an empty range topic

### Requirement: Manage the integration token on Access
Access SHALL display only token status until issuance, require the current PIN for issue, replacement or revocation and warn about plain HTTP, sender trust and interruptions before confirming. It SHALL show a new token once, allow copying, and discard it when dismissed, locked or navigated away. It SHALL never put it in a URL, browser storage or a diagnostic.

#### Scenario: Replacement
- **WHEN** the installer confirms replacement and leaves Access after copying the token
- **THEN** returning shows configured status only and the previous token is unusable

#### Scenario: Revocation warning
- **WHEN** the installer requests revocation
- **THEN** the warning explains that new reports will stop, readings will follow their normal lifetime and the last usable voltage and dynamic limit can remain in force

### Requirement: Figures have one decimal at most
The web page SHALL show every figure with one decimal at most, and without a decimal when it is whole.

#### Scenario: Power and energy
- **WHEN** the power is 7286 W and the session energy 7857 Wh
- **THEN** the page shows 7.3 kW and 7.9 kWh

#### Scenario: Whole figure
- **WHEN** the allowed maximum is 16000 mA
- **THEN** the page shows 16 A

### Requirement: The Charge screen shows the current with the power
The Charge screen SHALL show the measured current in the same block as the power, in smaller type: under the power during a charge, beside it on the shortest screens. It SHALL follow the power when it is greyed, and SHALL be absent when no current is known. The word "Power" SHALL be given to screen readers only: "kW" says it on screen.

#### Scenario: Charging with a battery value
- **WHEN** a charge runs at 7286 W and 31680 mA and the car gives its state of charge
- **THEN** the block shows 7.3 kW with 31.7 A under it, and the battery has its own tile

### Requirement: The details say that the link and the cable are in order
In the details the controller communication SHALL read "OK" while it limits nothing, and the cable SHALL show `cable_at_least_ma` as "32 A or more" while it limits nothing and that value is known. Like the other values they SHALL be greyed when the page has lost Nova, and hidden when the link is down.

#### Scenario: Cable that limits nothing
- **WHEN** the link is up and `cable_at_least_ma` is 32000
- **THEN** the details show "OK" for the controller communication and "32 A or more" for the cable

#### Scenario: Cable not read
- **WHEN** `cable_at_least_ma` is absent and `caps.cable` is null
- **THEN** the details show "—" for the cable

### Requirement: The Measurements page sets the overrun signal
The Measurements section SHALL offer a row "Limit exceeded signal" with its source, its latest value as Yes or No with its age, that it is optional and can only lower the current, and what the chosen source must send: ON or OFF over MQTT, true, false or null over HTTP. While the row has a source, it SHALL offer the overrun delay from 10 to 60 s with a slider, and say that charging drops to 6 A after it, and pauses without recent meter values.

#### Scenario: No signal
- **WHEN** no signal source is stored
- **THEN** the row is folded with the other optional measurements, and no delay is shown

#### Scenario: Signal chosen
- **WHEN** the installer chooses a source for the signal
- **THEN** the delay is shown at 15 s, and one save stores the source and the delay with the other measurements

#### Scenario: Signal over HTTP
- **WHEN** the installer chooses HTTP for the signal
- **THEN** the row shows the address, the field `grid_overrun` and the values true, false and null

#### Scenario: Signal stuck
- **WHEN** the last message said on 14 minutes ago
- **THEN** the row says Yes (Oui in French), 14 minutes ago

#### Scenario: Payload not understood
- **WHEN** the latest reading of the signal is the error `not_a_number`
- **THEN** the row says that the value cannot be read, and speaks of no number

### Requirement: Help of the overrun signal
The help of the overrun signal SHALL say in English and French how to choose the delay, that a charge at 6 A pauses only without recent meter values, and then until the signal ends, that the limit of the signal and the limit set in Nova should be the same, and that the signal is sent with every meter message, on and off alike, never by a timer that repeats the last state.

#### Scenario: Help opened
- **WHEN** the installer opens the "?" of the row
- **THEN** each of these four points is in the text, in the language of the page

### Requirement: The Load shedding section names the overrun signal
While the state gives the reason `overrun_signal`, the Load shedding section SHALL name the limit exceeded signal as the cause, in place of the state of the meter values, beside the cap in force and, during a pause that nothing else holds, say that charging resumes by itself.

#### Scenario: Charge held at 6 A
- **WHEN** `shedding.state` is `active`, `shedding.reason` is `overrun_signal` and the shedding cap is 6000 mA
- **THEN** the section names the limit exceeded signal and shows 6 A

#### Scenario: Paused by the signal without meter values
- **WHEN** `shedding.state` is `fallback`, `shedding.fallback` is `min`, `shedding.reason` is `overrun_signal` and the shedding cap is 0 mA
- **THEN** the section names the limit exceeded signal as the cause, says that charging resumes by itself, and does not say that it waits for new meter values

### Requirement: The status block says whether the vehicle is plugged in
With a live state and a known vehicle presence, the status block SHALL say "Plugged in" or "Unplugged" in a badge, in every mode and status, except where its title already says it. An unknown presence SHALL show nothing.

#### Scenario: Vehicle shown in every state
- **WHEN** a charge runs, is paused, has reached its limit or is stopped by mode Off, with the vehicle connected
- **THEN** the status block says "Plugged in"

#### Scenario: Unknown presence
- **WHEN** `vehicle_connected` is null, or the controller link is down
- **THEN** there is no badge

### Requirement: The wait for a start is not a fault
While a car waits by `manual-start` the Charge screen SHALL say in both languages that charging starts with Start. It SHALL NOT count this wait among the other items, nor colour the state as a problem.

#### Scenario: Plain wait
- **WHEN** a car waits by `manual-start` and nothing else is closed
- **THEN** the screen shows that sentence, no "other items" and no warning colour

### Requirement: No start is offered without a car
While `closed_gates` holds `manual_start` and `vehicle_connected` is false, the Charge screen SHALL offer neither "Start" nor "Resume", with or without a user pause or a reached limit. An unknown presence (null) SHALL NOT remove them.

#### Scenario: No car to start
- **WHEN** `closed_gates` holds `manual_start` and `vehicle_connected` is false
- **THEN** no action is offered, and the screen says that charging starts with Start

#### Scenario: Paused without a car
- **WHEN** the same holds during a user pause
- **THEN** "Resume" is not offered

#### Scenario: Presence unknown
- **WHEN** `closed_gates` holds only `manual_start` and `vehicle_connected` is null
- **THEN** "Start" is offered
