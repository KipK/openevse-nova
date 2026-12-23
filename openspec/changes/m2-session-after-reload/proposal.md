## Why

Reloading the page asks the installer for the PIN again, on the local address and behind a proxy alike (owner, 2026-12-23). The token lived in page memory only, so a reload lost a session that Nova still held.

## What Changes

- The UI keeps the installer token in the `sessionStorage` of the tab that logged in, so a reload keeps the session.
- Nothing else keeps it: no `localStorage`, IndexedDB, cookie or URL. The PIN and the passwords are still kept nowhere.
- A padlock in the header of every page locks the session, in place of the button at the bottom of the Installer page (owner, 2026-12-23: from another protected page, one had to know where that button was).
- The Wi-Fi step of the setup can be skipped: a session that survives a reload would otherwise hold the page there on a charger used through its access point only.
- Nova's session limits do not change: 600 s idle, 3600 s in all, two sessions, none after a restart.

## Capabilities

### New Capabilities

### Modified Capabilities

- `web-ui`: where the installer token is kept, and what a reload does.

## Impact

`web-ui` (preferences module, API client, installer access, source lint) and one paragraph of `api/openapi.yaml`. No firmware, route or `api_version` change. It replaces the decision "memory only" of `m1-api-v1` D9 and D11 and invariant I4 of `m1-web-ui`.
