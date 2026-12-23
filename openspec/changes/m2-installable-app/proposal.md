# Proposal: m2-installable-app

## Why

The owner wants Nova on a phone as a real app. On 2026-12-23 they opened the test charger through their own https reverse proxy. Chrome installed it, but the app opened with a dark bar at the top and its icon carried a small Chrome badge. The page has no web app manifest, so Chrome cannot know that it wants a window of its own.

The same work showed a second fault: behind a proxy with a login page, the current page shows live values but every command is refused, because it does not send the login cookie.

## What Changes

- **A manifest and a 512 px icon**, served by the charger. The page links the manifest only when it is opened over https.
- **A button "Installer sur mon téléphone"** in Settings, on a phone and over https only. On Android it opens Chrome's own installation window. On an iPhone it says where to tap.
- **Commands work behind a proxy with a login page.** The page sends its own site's cookies with its requests.
- **"Recharger la page"** beside the lost-connection message, over https only: an installed app has no address bar, and the proxy may ask for a login again.
- **A guide**, `docs/https-access.md`, with the conditions on the proxy, and a "?" beside "Extra host names" that leads to it.

On a plain http page nothing changes: no button, no text, no request (owner, 2026-12-23: the installation is offered only over https).

## Out of scope

- A page hosted elsewhere, on GitHub or another site (rejected by the owner, design D7).
- A certificate in the charger (TLS, after v1). The page will then install the same way, with no change here.
- Opening the app without a network, notifications, several chargers told apart by name or icon.
- Any change to the owner's proxy or Home Assistant.

## Safety impact

None on current, RAPI, authorization, energy or storage. The API and its Host and Origin check do not change. The installer password and its token work as before; Nova still ignores cookies. The guide repeats that anyone who reaches the page can start and stop a charge, so a proxy open to the Internet needs its own login.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: installation over https, use behind a login proxy, one more "?", the list of embedded files.

## Impact

`web-ui`, one content type in `firmware/esp32/build.rs`, the file lists of the build checks, `docs/`. About 1.6 kB more of embedded UI: a prototype measured 101,654 B of the 102,400 B allowed, so no new budget is asked. To be done before the UI part of `m2-solar-divert`, which already raises that budget.
