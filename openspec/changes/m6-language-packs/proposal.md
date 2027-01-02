# Proposal

## Why

Nova's page speaks English and French, both inside the firmware. Each further language would add about 13 KB to an image that is nearly full, for texts that most homes never read. The first public release needs more languages.

## What Changes

- The firmware holds English only. It is the language at the start, and the one shown wherever a translation is missing.
- Eleven languages can be added: French, Spanish, German, Czech, Dutch, Italian, Portuguese, Hungarian, simplified Chinese, Japanese and Korean.
- When the browser's language is one of them and the charger does not have it, the page offers it at the top, by its own name, as soon as the charger is on the home network. One press is enough for the whole house. Settings has the full list.
- The charger downloads the language from the project's site and keeps it. Three can be kept at a time on a 4 MB board, all of them on a 16 MB one, with the same firmware.
- With MQTT enabled, a language is added between two charges, not during one.
- No password is needed: the request names a language of the list, never an address or a text.
- After an update of Nova, the first page opened in a kept language has it brought to the new version.
- **BREAKING** for the units that run a development build: French is no longer in the image. Their page offers it at the first opening.

- The charger's two-line screen can be written in English and in those of these languages that use Latin letters, without accents. Their words are in the image: no download is needed. It cannot show Chinese, Japanese or Korean, and is in English for them.

After the first beta, in the same change (group 10 of the tasks): if the charger has no Internet, the browser fetches the file and hands it over, with the installer password. Until then such a charger is in English.

## Capabilities

### New Capabilities

- `language-packs`: what a pack is, how it is published, fetched, kept, served and replaced.

### Modified Capabilities

- `web-ui`: where the texts come from, the choice of the language, the one more file read at load.
- `local-api`: the routes and their errors.
- `published-updates` (added by `m6-github-update`): the site also holds the packs, and a page may have Nova contact it for a language.
- `mqtt`, `firmware-update`: a language also ends the MQTT session, and an update is refused meanwhile.
- `controller-display`, `config`: the languages of the two-line screen.
- `firmware-runtime`: the limit of the release image, from 80 % to 85 % of the update slot.

## Impact

`crates/api`, `nvs-map`, `firmware/esp32`, `web-ui`, `api/openapi.yaml`, `tools/release.sh`, `release.yml`, `site.yml`, `ci.yml`, both guides, `evse-core`, `config`. `m6-github-update` and `m6-mqtt-tls` are archived first: this change modifies a requirement that the first one adds.

The image loses 10 KB of page and gains 27 KB for the packs and 4 KB for the screen's words. Its limit goes from 1,572,864 to 1,671,168 B (owner, 2027-01-01, D12), which leaves about 89,000 B. Static RAM: 512 B at most, taken from the heap.

## Safety impact

No RAPI, current, authorization of a charge or energy code changes. **The MQTT session, encrypted or not, ends for the time of a download** (a few seconds, 30 s at most, plus the reconnection), as for an update: the unit has one network socket for both. So with MQTT enabled a download is refused while a charge runs, and ends if one starts: no overrun signal, meter value, Off or limit is lost during a charge. Sent during a cut without a charge, a command is lost, as when the broker restarts. Without MQTT a download may run during a charge: it writes flash one operation at a time, after any setting, mode or meter save. Reviewed by `safety-reviewer` on 2027-01-01, findings folded in; the code is reviewed again.

## Out of scope

- The help windows, which stay in English and French: the other languages show the English help. The guides too.
- The first setup in another language: a phone on the setup network has no Internet, and the charger has none yet.
- Names of the Home Assistant entities.
- Languages written from right to left.
- Packs made by users.
