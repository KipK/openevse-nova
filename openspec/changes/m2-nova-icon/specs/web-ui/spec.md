## ADDED Requirements

### Requirement: The Nova icon identifies the page
The UI SHALL give the browser the Nova icon, a dark "N" on a lime square, for the tab and for the phone's home screen. The letter SHALL be a drawn shape that depends on no font, the same in every use. The icon SHALL add no request to those the page makes at load. Nova SHALL serve a PNG picture of it at `/apple-touch-icon.png`, opaque and 180 by 180 pixels.

#### Scenario: Icon in the browser tab
- **WHEN** a browser loads the page
- **THEN** the page declares the Nova icon inside itself, and the browser requests no icon file from Nova

#### Scenario: Page added to an Android home screen
- **WHEN** the user adds the page to the home screen of an Android phone
- **THEN** the home screen shows the Nova icon, not a letter or a picture made up by the phone

#### Scenario: Icon file for iPhones
- **WHEN** a phone requests `/apple-touch-icon.png`
- **THEN** it gets an opaque PNG of 180 by 180 pixels that shows the same drawing as the tab icon

### Requirement: The page shows the Nova icon while it loads
Until the application starts, the page SHALL show the Nova icon in its centre with a ring turning around it and no percentage, in the light or dark colours of the system. It SHALL appear only after 0.5 s. The ring SHALL stand still under `prefers-reduced-motion`. The loading screen SHALL be removed as soon as the application is displayed, without waiting for the first state, so that it never covers a message of the application.

#### Scenario: Fast load
- **WHEN** the application starts within 0.5 s
- **THEN** the loading screen is never visible

#### Scenario: Slow load
- **WHEN** the application script takes 2 s to arrive
- **THEN** the icon and its turning ring are visible in the centre from 0.5 s until the application is displayed

#### Scenario: Unreachable charger after the page loaded
- **WHEN** the application starts and no state can be read
- **THEN** the loading screen is gone and the application shows its own connection message

#### Scenario: Reduced motion while loading
- **WHEN** the system asks for reduced motion and the page is loading
- **THEN** the icon is shown and its ring does not turn

### Requirement: A page that does not start says so
When the application has not started 15 s after the page opened, the page SHALL stop the ring and show, in English and in French, that loading is slow and that the Wi-Fi should be checked, with a link that reloads the page. These texts are part of the page itself, because no locale file is loaded yet. If the application starts later, it SHALL replace them.

#### Scenario: Script missing
- **WHEN** the application script cannot be loaded
- **THEN** after 15 s the ring stops, and the two sentences and the reload link are visible and available to a screen reader

#### Scenario: Script that fails at start
- **WHEN** the application script is loaded but stops with an error before the application is displayed
- **THEN** the sentences and the reload link are shown in the same way

#### Scenario: Browser without JavaScript
- **WHEN** JavaScript is disabled
- **THEN** only the message that Nova needs JavaScript is shown, without the loading screen

## MODIFIED Requirements

### Requirement: The UI is served from the firmware image within its size budget
The page SHALL load at most two assets, served from the firmware image. The image MAY also hold small files that phones request on their own: the captive success page and the home-screen icon. The gzip sizes of all these files, as embedded, SHALL total at most 102,400 B. The UI SHALL load no resource from any other origin (no CDN, font or image), with one exception: a help text that the user opens. It SHALL issue no request at load other than its two assets and the API calls of the data flow.

#### Scenario: UI over the size budget
- **WHEN** a build produces UI files totalling more than 102,400 B gzip
- **THEN** the UI check and the firmware build fail

#### Scenario: Design tokens add no asset
- **WHEN** the page is loaded
- **THEN** it requests exactly two files, `index.html` and `app.js`, and the design tokens apply

#### Scenario: Unexpected file in the build
- **WHEN** the UI build writes a file other than `index.html`, `app.js`, `success.html` and `apple-touch-icon.png`
- **THEN** the UI check fails

#### Scenario: Setup without internet
- **WHEN** a phone joined to the provisioning access point opens `http://192.168.4.1/`
- **THEN** the UI loads completely with no request to any other host
