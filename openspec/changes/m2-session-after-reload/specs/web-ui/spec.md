## RENAMED Requirements

- FROM: `### Requirement: Installer access uses a PIN session held in memory`
- TO: `### Requirement: Installer access uses a PIN session kept by the tab`

## MODIFIED Requirements

### Requirement: Installer access uses a PIN session kept by the tab
Installer pages SHALL require a PIN login, show a countdown while locked out, show the host on the login form when it is an extra host name, offer a Lock action that logs out, and return to the login on any installer 401. The token SHALL be kept only in page memory and in the session storage of the tab, so that a reload keeps the session. It SHALL be removed from the tab as soon as Lock is pressed, the page learns that the session ended, or the unit is no longer claimed.

#### Scenario: Token never persisted
- **WHEN** the installer logs in and uses installer pages
- **THEN** the token is in the session storage of that tab, and no other storage area, cookie or URL contains it

#### Scenario: Reload keeps the session
- **WHEN** the installer reloads the page while the session is live
- **THEN** the installer pages are open without asking for the PIN

#### Scenario: Reload after the session ended
- **WHEN** the page reloads after Nova restarted, and the installer opens a settings page
- **THEN** the login is shown with "Session ended. Log in again.", and the token is removed

#### Scenario: Locked, then reloaded
- **WHEN** the installer presses Lock and reloads the page, even while another request is under way
- **THEN** the PIN is asked

#### Scenario: Update after the session ended
- **WHEN** the page reloads on the firmware page after the session ended, and the installer starts an update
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

## ADDED Requirements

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
