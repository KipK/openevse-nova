# Proposal

## Why

To update Nova today, the user finds the right file on GitHub, downloads it, then sends it from the browser. The charger can fetch it by itself.

## What Changes

- Each published version is on the project's GitHub release page, as usual, and the same file is put on its GitHub Pages site for the charger, with a small file that names the latest one. A bad version is withdrawn by marking its release as a prerelease and running the workflow again.
- The Firmware page gets a "Check for updates" button. If there is a newer version, one press installs it.
- The charger downloads the image itself over TLS and writes it as it arrives. The page may be closed meanwhile, and shows the update when it is opened again.
- Every guard of the update by file applies: PIN, no update during a charge, charger held paused, checks of the image, automatic return to the previous version.
- Sending a file stays, and needs no Internet.

## Capabilities

### New Capabilities

- `published-updates`: what the project publishes, how the page finds it, how the charger fetches it.

### Modified Capabilities

- `firmware-update`: a second way in; end of the hold and size of the image, for each way.
- `network`: Nova's own restart after a first setup waits for the end of an update.
- `local-api`: the route and its errors.
- `web-ui`: the button, an update followed from the state, and the one more file the page may read from GitHub.
- `http-server`: size limit of the page.
- `firmware-runtime`: size limit of the release image, now with TLS.

## Impact

`crates/api`, `crates/config`, `firmware/esp32` (the upload code, split in two), web UI, `api/openapi.yaml`, two publication workflows, both guides. Needs `m6-tls-client`. Estimate: 8 to 14 KB of flash, no memory held outside an update.

The owner enabled GitHub Pages on the repository on 2026-12-31. One setting is still asked of them: releases that cannot be changed once published (tasks 1.3).

## Safety impact

The update holds the charger paused, as the update by file does, and lasts longer if the network is slow (300 s at most). No RAPI or current code changes. A cut resumes by itself, within these 300 s. `safety-reviewer` checks the design and the shared update path.

## Decided by the owner (2026-12-31)

1. **Size of the page**: 134,144 B instead of 131,072 B (+3 KB), for this change and `m6-mqtt-tls`. The French texts leave the image once language packs can be downloaded, in a later change: about 13,700 B less (build without them, 2026-12-31, zlib).
2. **No signature of the images**, see design D6.

## Out of scope

- Automatic installation, and any check without a press.
- An update entity in Home Assistant: next step, on the same route.
- Going back to an older version, test versions, updates of the OpenEVSE controller.
- Language packs. The browser can read them from the same site and hand them to the charger, without TLS in the charger.
