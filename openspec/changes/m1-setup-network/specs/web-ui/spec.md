# Spec Delta

## MODIFIED Requirements

### Requirement: First run sets up the unit over the access point
On an unclaimed unit the UI SHALL run setup in this order: create the PIN and log in, optionally change the access-point password, set the installer maximum, choose the Wi-Fi network and join it live, then an end page. The end page SHALL show Nova's new address and its `<hostname>.local` name, and SHALL send no restart until the user asks to open Nova on the network.

#### Scenario: Fresh unit
- **WHEN** a phone opens the UI of an unclaimed unit over its access point
- **THEN** the setup starts at PIN creation, and after a successful join the end page shows the station IPv4 address and `http://<hostname>.local` before any restart is sent

#### Scenario: Wrong Wi-Fi password during setup
- **WHEN** the join of the Wi-Fi step ends `failed` with reason `wrong_password`
- **THEN** the UI stays on the Wi-Fi step, says the password was refused, keeps the chosen network and asks for the password again

### Requirement: Setup resumes on a claimed unit that is not set up
On a claimed unit that is not commissioned, or has no stored Wi-Fi network as read with the installer session from `installer/system`, the UI SHALL offer to continue setup after an installer login: at the installer maximum step when not commissioned, else at the Wi-Fi step. Opened through the access point while `info.network.join` shows a successful join, the UI SHALL show the end page without asking for a login first.

#### Scenario: Reload mid-setup
- **WHEN** the page reloads after the installer maximum was set and before any Wi-Fi network was stored
- **THEN** after login, `installer/system` shows no SSID and setup resumes at the Wi-Fi step

#### Scenario: Portal window reopened after the join
- **WHEN** the phone dropped from the access point during a successful join and the portal window opens the UI again
- **THEN** the end page shows the new address with no login, and "Open Nova on my network" asks for the PIN only when it is used

### Requirement: The Wi-Fi section scans and accepts a hidden network
The Wi-Fi section SHALL show the current network status, list scanned networks by signal with their open or secured mark, allow a manual SSID for a hidden network, and store the choice with the installer session. Opened through the access point, it SHALL use the setup join and show its outcome; opened through the station, it SHALL say that the choice applies at the next restart. SSIDs SHALL be rendered as plain text.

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
- **THEN** the UI sends `PUT /api/v1/installer/system`, starts no join, and says that the change applies at the next restart

## ADDED Requirements

### Requirement: The portal window offers the real browser
When the UI is opened at `http://192.168.4.1/?portal`, the first setup page SHALL offer to continue in the phone's browser at `http://192.168.4.1`, with a copy action, as well as to continue in the portal window. Choosing the browser SHALL release the portal for this phone (`POST /api/v1/setup/portal-done`) and then tell the user to open the browser at that address.

#### Scenario: Portal window on a fresh unit
- **WHEN** the OS opens the portal window on `http://192.168.4.1/?portal` of an unclaimed unit
- **THEN** the welcome page offers "Continue in my browser" with the address `http://192.168.4.1` and a copy action, and "Continue here"

#### Scenario: Continue in the browser
- **WHEN** the user chooses "Continue in my browser"
- **THEN** the UI posts `portal-done` once, and then shows the address to open and no setup form

### Requirement: The end page follows Nova to its new address
On the end page, "Open Nova on my network" SHALL send the installer restart. The page SHALL then check the station address it showed until that address answers, and SHALL navigate there only after an answer. If no answer arrives within 60 s, it SHALL show the address, `http://<hostname>.local` and what to check, and keep checking. The copy action SHALL work on a plain-HTTP page.

#### Scenario: Back on the home network
- **WHEN** the user taps "Open Nova on my network" in a browser, Nova restarts, and the phone returns to the home network
- **THEN** the page navigates to `http://<station address>/` only after a request to that address has been answered

#### Scenario: Phone does not return to the home network
- **WHEN** no request to the station address is answered within 60 s of the restart
- **THEN** the page shows the address, `http://<hostname>.local`, and a hint to reconnect the phone to the chosen network, and it keeps checking

#### Scenario: Copy without a secure context
- **WHEN** the user taps the copy action on the end page served at `http://192.168.4.1/`
- **THEN** the station address is copied to the clipboard, and the page says so
