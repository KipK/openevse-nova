# Proposal

## Why

To update Nova today, the user finds the right file on GitHub, downloads it, then sends it from the browser. The charger can fetch it by itself.

## What Changes

- Each published version is on the project's GitHub release page, as usual, and the same file is put on its GitHub Pages site for the charger, with a small file that names the latest ones. A bad version is withdrawn by deleting its release and running the workflow again.
- Three channels: **stable** (`v1.2.0`), **beta** (`v1.3.0-beta.2`, a prerelease) and **development** (the last commit of the main branch that passed every test, without a release page). The user chooses on the page, which starts on the channel of the running version. Nothing is stored in the charger.
- An older version can be installed too. The page then says that some settings may be lost.
- A version is published by starting a workflow by hand. Its tag is created last, once every check has passed.
- Nothing is published, in any channel, from a commit that did not pass every automatic test.
- The Firmware page gets a "Check for updates" button. If the channel has another version, one press installs it.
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
- `web-ui`: the button, the channels, an update followed from the state, the one more file the page may read from GitHub, and the help of a beta.
- `http-server`: size limit of the page.
- `firmware-runtime`: size limit of the release image, now with TLS.

## Impact

`crates/api`, `crates/config`, `firmware/esp32` (the upload code, split in two), web UI, `api/openapi.yaml`, two publication workflows, the night run of the tests, the version stamp of the build, both guides. Needs `m6-tls-client`. Estimate: 8 to 14 KB of flash, no memory held outside an update.

The owner enabled GitHub Pages on 2026-12-31, and releases that cannot be changed once published on 2027-01-01.

## Safety impact

The update holds the charger paused, as the update by file does, and lasts longer if the network is slow (300 s at most). No RAPI or current code changes. Beta and development bring less tried images to real chargers: only commits that passed every automatic test are published, and the page warns. An older version ignores the options that it does not know, protections included: the page says to check the settings. A cut resumes by itself, within these 300 s. `safety-reviewer` checks the design and the shared update path.

## Decided by the owner (2026-12-31)

1. **Size of the page**: 134,656 B instead of 131,072 B, for this change and `m6-mqtt-tls`: 134,144 B on 2026-12-31, then 512 B more for the channels (2027-01-01). The French texts leave the image once language packs can be downloaded, in a later change: about 13,700 B less (build without them, 2026-12-31, zlib).
2. **No signature of the images**, see design D6.
3. **Three channels** in the update page: stable, beta, development. The three need every test passed for their commit; development is published each night or by hand (2027-01-01).
4. **An older version may be installed**, with a message and not a refusal (2027-01-01).
5. **First publications**, in this repository: the first development version, then `v1.0.0-beta.1` once the former is installed from GitHub on the dev board without a problem (2027-01-01).

## Out of scope

- Automatic installation, and any check without a press.
- An update entity in Home Assistant: next step, on the same route.
- Settings converted for an older version: what it cannot read takes its careful value. Updates of the OpenEVSE controller.
- Corrections of an older version beside a beta under way: every version comes from the main branch.
- Language packs. The browser can read them from the same site and hand them to the charger, without TLS in the charger.
