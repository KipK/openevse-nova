# Proposal

## Why

To update Nova today, the user finds the right file on GitHub, downloads it, then sends it from the browser. The charger can fetch it by itself.

## What Changes

- Each published version is put on the project's GitHub Pages site, with a small file that names the latest one.
- The Firmware page gets a "Check for updates" button. If there is a newer version, one press installs it.
- The charger downloads the image itself over TLS and writes it as it arrives. The page may be closed meanwhile.
- Every guard of the update by file applies: PIN, no update during a charge, charger held paused, checks of the image, automatic return to the previous version.
- Sending a file stays, and needs no Internet.

## Capabilities

### New Capabilities

- `published-updates`: what the project publishes, how the page finds it, how the charger fetches it.

### Modified Capabilities

- `firmware-update`: a second way in.
- `local-api`: the route and its errors.
- `web-ui`: the button, and the one more file the page may read from GitHub.
- `http-server`: size limit of the page.

## Impact

`crates/api`, `firmware/esp32` (the upload code, split in two), web UI, `api/openapi.yaml`, a publication workflow, both guides. Needs `m6-tls-client`. Estimate: 8 to 14 KB of flash, no memory held outside an update.

The owner enables GitHub Pages on the repository.

## Safety impact

The update holds the charger paused, as the update by file does, and lasts longer if the network is slow (300 s at most). No RAPI or current code changes. `safety-reviewer` checks the design and the shared update path.

## Decisions left to the owner

1. **Size of the page**: 15 B are left of 131,072 B. This change and `m6-mqtt-tls` need about 2 to 3 KB together. Proposed: 134,144 B (+3 KB).
2. **Signature of the images**: not proposed now, see design D6.

## Out of scope

- Automatic installation, and any check without a press.
- An update entity in Home Assistant: next step, on the same route.
- Going back to an older version, test versions, updates of the OpenEVSE controller.
- Language packs. The browser can read them from the same site and hand them to the charger, without TLS in the charger.
