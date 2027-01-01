# Proposal

## Why

Nova's page speaks English and French, both inside the firmware. Each further language would add about 13 KB to an image that is nearly full, for texts that most homes never read. The first public release needs more languages.

## What Changes

- The firmware holds English only. It is the language at the start, and the one shown wherever a translation is missing.
- Ten languages can be added: French, Spanish, German, Czech, Dutch, Italian, Portuguese, simplified Chinese, Japanese and Korean.
- When the browser's language is one of the ten and the charger does not have it, the page offers it at the top, by its own name. One press is enough for the whole house. Settings has the full list.
- The charger downloads the language from the project's site and keeps it. Three can be kept at a time.
- No password is needed: the request names a language of the list, never an address or a text.
- After an update of Nova, the first page opened in a kept language has it brought to the new version.
- **BREAKING** for the units that run a development build: French is no longer in the image. Their page offers it at the first opening.

After the first beta, in the same change (group 9 of the tasks):

- If the charger has no Internet, the browser fetches the file and hands it over, with the installer password.
- The charger's two-line screen can be written in the seven of these languages that use Latin letters, without accents. Until then it stays in English or French. For Chinese, Japanese and Korean it is in English.

## Capabilities

### New Capabilities

- `language-packs`: what a pack is, how it is published, fetched, kept, served and replaced.

### Modified Capabilities

- `web-ui`: where the texts come from, the choice of the language, the one more file read at load.
- `local-api`: the routes and their errors.
- `published-updates` (added by `m6-github-update`): the site also holds the packs, and a page may have Nova contact it for a language.
- `controller-display`, `config`: the languages of the two-line screen, after the first beta.

## Impact

`crates/api`, `nvs-map`, `firmware/esp32`, `web-ui`, `api/openapi.yaml`, `tools/release.sh`, `release.yml`, `site.yml`, both guides; `evse-core` and `config` after the first beta. `m6-github-update` and `m6-mqtt-tls` are archived first: this change modifies a requirement that the first one adds.

The image should lose about 13 KB of page and gain 6 to 9 KB, then 4 KB for the screen's words (estimates). Static RAM: 512 B at most, taken from the heap.

## Safety impact

No RAPI, current, authorization of a charge or energy code changes. A download may run during a charge: it writes flash one operation at a time, after any setting, mode or meter save. **The MQTT session, encrypted or not, ends for the time of the download** (a few seconds, 30 s at most), as for an update: the unit has one network socket for both. Meter values that come by MQTT age meanwhile, load shedding applies its usual rule if they get too old, and an overrun signal sent during that time is lost, as when the broker restarts. Nova never starts one by itself, and the page only on a press while a charge runs. `safety-reviewer` checks these points and the open routes.

## Out of scope

- The help windows, which stay in English and French: the other languages show the English help. The guides too.
- The first setup in another language: a phone on the setup network has no Internet, and the charger has none yet.
- Names of the Home Assistant entities.
- Languages written from right to left.
- Packs made by users.
