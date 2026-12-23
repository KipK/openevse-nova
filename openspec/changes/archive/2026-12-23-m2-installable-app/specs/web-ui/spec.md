## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: The UI is served from the firmware image within its size budget
The page SHALL load at most two assets, served from the firmware image. The image MAY also hold small files that phones and browsers request on their own. The gzip sizes of all these files, as embedded, SHALL total at most 102,400 B. The UI SHALL load no resource from any other origin, except a help text that the user opens. At load it SHALL request only its two assets and the API calls of the data flow, and over `https://` the manifest and its icon.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI files totalling more than 102,400 B gzip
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

### Requirement: Help opens in a small window on request
The Measurements, MQTT and Load shedding sections, and the extra host names of the Installer section, SHALL offer a "?" button beside the settings that have a help text. Its accessible name SHALL name that setting. It SHALL open a window over the page with the help text, and closing the window SHALL return the focus to the button and leave the page, with its unsaved edits, as it was. The setup steps SHALL offer no "?" button. While a window of the UI is open, the page behind it SHALL NOT scroll.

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
