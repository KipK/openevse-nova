# Spec Delta

## MODIFIED Requirements

### Requirement: First run sets up the unit over the access point
On an unclaimed unit the UI SHALL run setup in this order: create the PIN and log in, optionally change the access-point password, set the installer maximum, choose the Wi-Fi network and join it live, then an end page. The end page SHALL show Nova's new station address and its `<hostname>.local` name from the moment the join succeeded, and SHALL send no restart until the user asks to open Nova on the network.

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

#### Scenario: Browser opened after the join
- **WHEN** the UI is opened at `http://192.168.4.1/` in another window or browser after a successful join
- **THEN** the end page shows the new address with no login, and "Open Nova on my network" asks for the PIN only when it is used

### Requirement: The Wi-Fi section scans and accepts a hidden network
The Wi-Fi section SHALL show the current network status, list scanned networks by signal with their open or secured mark, allow a manual SSID for a hidden network, and apply the choice with the installer session through a Wi-Fi join, on the access point and through the station alike, showing the join's outcome. It SHALL show a Wi-Fi change as applied only on the join's own `joined` outcome, the join's own number being the one that follows the number shown before the request when the reply was lost, or, when Nova reports no join, when `info.network.station` names the chosen SSID with an address and that SSID differs from the one before the request; it SHALL never show a failure without an answer from Nova. SSIDs SHALL be rendered as plain text.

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

#### Scenario: Join reply lost through the station
- **WHEN** the join request fails on a network error and Nova answers again with the join number that follows the one shown before the request
- **THEN** the UI shows that join's outcome as its own

#### Scenario: Join reply lost and Nova restarted
- **WHEN** the join request fails on a network error and Nova answers again with no join in `info`
- **THEN** the UI shows the change as applied only if `info.network.station` names the chosen SSID with an address and that SSID differs from the one before the request; with the same SSID it says that Nova is on that network and that the new password is not confirmed; otherwise it says the change did not apply

#### Scenario: Nova gone after a join on the access point
- **WHEN** a join was sent through the access point and Nova has not answered at 192.168.4.1 for 60 s, without a join outcome
- **THEN** the UI shows how to reach Nova on the chosen network, with `http://<hostname>.local`, keeps checking, and shows no failure

#### Scenario: Join while Nova is busy
- **WHEN** a join request answers 503 `busy`
- **THEN** the UI says Nova is busy, sends the same request again every 3 s for at most 30 s, one request at a time, and then offers "Try again"

#### Scenario: Nova not back after a change through the station
- **WHEN** Nova has not answered 60 s after a join request sent through the station
- **THEN** the UI shows how to reach Nova on the chosen network, with `http://<hostname>.local`, keeps checking, and shows no failure

### Requirement: Credentials do not linger in the browser
A PIN, a new or current PIN, a Wi-Fi password or an access-point password SHALL never appear in a URL, in browser storage or in the browser console, and its field SHALL be cleared once its request is sent. Credential forms SHALL be posted by script only (`method="post"`, default submission prevented). The Wi-Fi password SHALL be sent only in a Wi-Fi join request: left out only when the chosen network is the stored one and the user typed no new password, sent empty for an open network, and otherwise sent as typed.

#### Scenario: Stored network joined again without a new password
- **WHEN** the installer joins the stored network again and leaves the password field empty
- **THEN** the join request carries no `wifi_psk` member

#### Scenario: Open network chosen
- **WHEN** the installer picks another network that is open
- **THEN** the join request carries `wifi_psk` as an empty string, never the absent member

#### Scenario: System form carries no Wi-Fi field
- **WHEN** the installer saves the system form
- **THEN** the system PUT carries neither `wifi_ssid` nor `wifi_psk`

#### Scenario: Login fields after sending
- **WHEN** a login request has been sent, whatever its answer
- **THEN** the PIN field is empty and no URL, storage area or console line holds the PIN

## ADDED Requirements

### Requirement: The portal window offers the real browser
When the UI is opened at `http://192.168.4.1/?portal`, the first page SHALL offer, before any login, to open the setup in the phone's browser where the system allows it, to continue in the portal window, and the address `http://192.168.4.1` with a copy action and `http://<hostname>.local`. The UI SHALL rely on no portal window closing by itself.

#### Scenario: Continue here
- **WHEN** the user chooses "Continue here"
- **THEN** the setup runs in the portal window, and its end page offers "Open in browser" again with the station address and `.local` name

### Requirement: The browser offer depends on the system
On Android the browser offer SHALL be the link `intent://<hostname>.local/#Intent;scheme=http;end`, with the unit's hostname. On an iPhone, an iPad or a Mac it SHALL navigate to `/success.html` on 192.168.4.1, a static page whose content is Apple's captive-portal success page, with a hint naming `http://192.168.4.1` for when no browser opens. On other systems there SHALL be no browser offer.

#### Scenario: Portal window on Android
- **WHEN** the OS opens `http://192.168.4.1/?portal` in a portal window whose user agent contains `Android`
- **THEN** the first page shows "Open in browser" linking to `intent://<hostname>.local/#Intent;scheme=http;end`, "Continue here", and the address with a copy action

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
On the end page, "Open Nova on my network" SHALL send the installer restart after a confirmation that asks the user to note the address shown. The page SHALL then check the station address it showed until that address answers, and SHALL navigate there only after an answer. If no answer arrives within 60 s, it SHALL show the address, `http://<hostname>.local` and what to check, and keep checking. The copy action SHALL work on a plain-HTTP page.

#### Scenario: Back on the home network
- **WHEN** the user taps "Open Nova on my network" in a browser, Nova restarts, and the phone returns to the home network
- **THEN** the page navigates to `http://<station address>/` only after a request to that address has been answered

#### Scenario: Phone does not return to the home network
- **WHEN** no request to the station address is answered within 60 s of the restart
- **THEN** the page shows the address, `http://<hostname>.local`, and a hint to reconnect the phone to the chosen network, and it keeps checking

#### Scenario: Address noted before the restart
- **WHEN** the user taps "Open Nova on my network"
- **THEN** the confirmation shows the station address and `http://<hostname>.local` before the restart is sent

#### Scenario: Copy without a secure context
- **WHEN** the user taps the copy action on the end page served at `http://192.168.4.1/`
- **THEN** the station address is copied to the clipboard, and the page says so
