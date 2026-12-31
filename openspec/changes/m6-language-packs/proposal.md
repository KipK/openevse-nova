# Proposal

## Why

Nova's page speaks English and French, both inside the firmware. Each further language would add about 13 KB to an image that is nearly full, for texts that most homes never read. The first public release needs more languages.

## What Changes

- The firmware holds English only. It is the language at the start, and the one shown wherever a translation is missing.
- Ten languages can be added: French, Spanish, German, Czech, Dutch, Italian, Portuguese, simplified Chinese, Japanese and Korean.
- The user picks one in Settings, or at the end of the first setup. The charger downloads it from the project's site and keeps it. Three can be kept at a time.
- No password is needed: the request names a language of the list, never an address or a text.
- After an update of Nova, the charger brings the languages it keeps to the new version.
- If the charger has no Internet, the browser fetches the file and hands it over, with the installer password.
- The charger's two-line screen can be written in the seven of these languages that use Latin letters, without accents. For Chinese, Japanese and Korean it is in English.
- **BREAKING** for the units that run a development build: French is no longer in the image and has to be added once.

## Capabilities

### New Capabilities

- `language-packs`: what a pack is, how it is published, fetched, kept, served and replaced.

### Modified Capabilities

- `web-ui`: where the texts come from, the choice of the language, the one more file read at load.
- `local-api`: the routes and their errors.
- `controller-display`, `config`: the languages of the two-line screen.
- `session-history`: the data partition is shared, the history keeps its two sectors.
- `published-updates` (added by `m6-github-update`): the site also holds the packs, and Nova may contact it once after an update.

## Impact

`crates/api`, `evse-core`, `config`, `nvs-map`, `firmware/esp32`, `web-ui`, `api/openapi.yaml`, the publication workflow, both guides. Needs `m6-tls-client` and `m6-github-update` on `main` first. The image should lose about 13.7 KB of page and gain 8 to 12 KB, 4 of them for the screen's words (estimates).

## Safety impact

No RAPI, current, authorization of a charge or energy code changes. A download may run during a charge: it writes flash one operation at a time, after any setting, mode or meter save, and stops for an update or a factory reset. With MQTT over TLS, the session ends for the time of the download (30 s at most), and meter values that come by MQTT age meanwhile: load shedding applies its usual rule if they get too old. `safety-reviewer` checks these points and the open routes.

## Out of scope

- The help windows, which stay in English and French: the other languages show the English help. The guides too.
- Names of the Home Assistant entities.
- Languages written from right to left.
- Packs made by users.
