## MODIFIED Requirements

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

### Requirement: A refused first claim is treated as a possible takeover
When creating the first PIN answers 409 `pin_already_set`, the UI SHALL first log in with the same PIN and continue setup if that succeeds. When that login fails, or a login answers 401 while the state reports `pin_status: claimed` on a unit the user is setting up, the UI SHALL warn that someone else may have claimed the unit and SHALL tell how to erase it, with the button of the Wi-Fi board or by USB.

#### Scenario: Someone claimed first
- **WHEN** the first-PIN request answers 409 `pin_already_set`
- **THEN** the UI shows the possible-takeover warning with the erase instructions
