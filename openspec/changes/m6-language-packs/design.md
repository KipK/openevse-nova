# Design

## Context

Direction of the owner since 2026-12-15: English in the image, other languages as packs in the data partition. On 2026-12-31: the ten languages, English at the start, three kept at a time, European Portuguese and simplified Chinese, the download by the charger once TLS is there, and the two-line screen translated too, in English where its characters are missing. This change starts after `m6-tls-client` and `m6-github-update` are merged.

Crates touched: `api` (codes, routes, admission, format of a place, tested on the host), `nvs-map` (area in the partition), `evse-core` (words of the screen), `config` (choice of its language), `firmware/esp32` (download, flash, serving), web UI, publication workflow.

## Facts

| # | Fact | Evidence |
|---|---|---|
| L1 | The page has 1,001 texts. The French file is 66,758 B compact, 19,261 B with gzip | measured on `fe4d2d2b` |
| L2 | Without the French texts the page is about 13,700 B smaller | build of 2026-12-31, `m6-github-update` |
| L3 | The data partition has 32 sectors of 4 KiB on the 4 MB table, 864 on the 16 MB one. The history uses the first two; the flash churn of the test images the last one | `partitions/`, `crates/nvs-map/src/partition.rs` |
| L4 | Texts are looked up by key: the language, then English, then the key. Plural forms already follow `Intl.PluralRules` | `web-ui/src/lib/i18n.svelte.ts` |
| L5 | No text is ever inserted as HTML | no `{@html}` in `web-ui/src` |
| L6 | The language is a choice of each browser, in its own storage | `web-ui/src/lib/prefs.ts` |
| L7 | A TLS connection takes about 15,300 B of heap, one at a time, and needs the clock | `m6-tls-client` A17, D7 |
| L8 | Pages lets any page read its files and serves ranges | `m6-github-update` B2, B3 |
| L9 | A phone on the setup network has no Internet, but the charger has it once it joined the home Wi-Fi | `web-ui`, setup |
| L10 | The nine other files are 18,990 to 20,544 B with gzip, screen words included; the largest is Japanese | `locales.mjs`, 2026-12-31 |
| L11 | The screen has 16 columns, and Nova sends it printable ASCII only. Its words are 30 short texts per language in static tables of `evse-core`; six more languages are about 4 KB | `crates/evse-core/src/screen.rs`, estimate |

## Decisions

### D1. A pack is the locale file, compressed

`web-ui/src/locales/<code>.json`, made compact, then gzip. Codes: `fr`, `es`, `de`, `cs`, `nl`, `it`, `pt`, `zh`, `ja`, `ko`. The charger stores it and serves it as it is, with `Content-Encoding: gzip`: it never unpacks it. The browser does, and takes only texts whose key exists in English.

Portuguese is the one of Portugal and Chinese is simplified, until someone asks for another.

*Rejected*: the texts without their keys (5.8 KB less in French), which ties a pack to one exact build: an update without Internet would lose the language.

### D2. Four places, three languages

The four places follow the history: sectors 2 to 29, seven sectors each, 28,672 B, of which 64 B describe the pack (code, version, length, SHA-256). A new pack goes into the free place. Its description is written last, then the old pack of the same language is erased. A power cut at any point leaves the old one or the new one. The same numbers on both flash sizes, so that every charger behaves alike.

If two complete packs of one language are found at the start, the one that has the version of the image wins, else the first; the other is erased at the next write, not at boot.

### D3. The charger downloads, from a code only

`PUT /api/v1/languages/{code}` without a body. The address is `lang/<version>/<code>.json.gz` below the project's site, made of fixed text, the version of the image and a code of the list. A build that is not a published version uses `main`, as the help does.

The content is therefore always the project's own, which is why no password is asked: a guest can add a language, not write a text. `DELETE` on the same address removes one. Both are bounded to 10 an hour, for the flash.

This is what TLS brings. With the browser alone, a password would be needed, the languages would stay old after an update until someone opens the page, and the end of the first setup could not offer them (L9).

### D4. The browser as the way out

When the charger answers that it cannot download, the page offers to do it: it reads the same file from the same site, and sends it to `PUT /api/v1/installer/languages/{code}`. This route takes a body, so it needs an installer session. It opens no TLS and needs no clock. It also serves the test images.

### D5. After an update

Once the new image is confirmed and the clock is set, Nova downloads again the packs whose version is not its own, once per start. Until then, and without Internet, the old pack goes on: new texts are in English, the others stay. A text whose meaning changes gets a new key, so an old translation is never shown for it.

### D6. The page

At the start the page wants the language stored by this browser, else the browser's own if it is one of the ten. If it is not English, it asks the charger for the pack behind the loading screen, 3 s at most, then starts in English. The list of the languages kept is in `info`.

Settings lists English, the languages kept, then the others as "Add". A name is always written in its own language. The last step of the setup offers the language of the browser when it is one of the ten.

### D7. Memory and TLS lock

The download reads ranges of 4,096 B like the update, so at most one sector is in RAM. The lock on the TLS connection is taken from MQTT when MQTT uses it, as an update does, and given back at the end. An unencrypted MQTT session stays connected.

### D8. Translations

The files are translated from the English and the French texts, then read again by a second pass that sees the screen. Corrections by users come as GitHub issues. `web-ui/scripts/locales.mjs` checks each file: known keys only, the same `{placeholders}`, every plural form of the language, no HTML, and for `lcd.*` plain ASCII within the columns. The first version of the ten files was made on 2026-12-31 by one agent per language, then read again by another one, with the sensitive texts translated back into English. The Charge screen was checked in each of them at 360×640, 390×844 and 1280×720 in every situation. Left to native speakers: in Czech, Nova declined or not; in Korean, the double particles after a value; in Italian and Spanish, `connettore` and `conector` for the plug of the cable.

A missing text is a warning on `main` and an error on a version tag.

Labels must fit: the layout tests of the Charge screen run in each language.

### D9. The two-line screen

Its words are in the same translation files as the page, under `lcd.*` (owner, 2026-12-31), so one file holds a whole language. The build makes the tables of `evse-core` from them, for the eight languages in Latin letters: English, French, and Spanish, German, Czech, Dutch, Italian, Portuguese. The page and the published packs leave these keys out. The words are in the image and do not depend on a pack, so the screen keeps its language without Internet, after an update and with any three packs. Accents are dropped, German uses `ae`, `oe`, `ue`. Every language but English writes a decimal comma.

The choice stays apart from the page's: the screen is one for the house, the page is each browser's. The page only proposes its own language, or English for Chinese, Japanese and Korean, which are not in the list.

*Rejected*: the words read from the packs. The charger does not unpack them, so a second, plain part would be needed, and a removed pack would change the screen, to save 4 KB.

## Failure modes

| Step | Event | Result |
|---|---|---|
| Add | Unknown code | 404, nothing opened |
| | Three languages kept already | 409 `languages_full`; the page asks which one to remove |
| | No clock, other TLS use, low memory | 409 `clock_not_set` or 503 `busy`; the page offers its own download |
| | Update or factory reset running | 409 `update_in_progress` or 503 `busy` |
| Download | Network, certificate, not published | 502 `download_failed` with its reason; what was kept stays |
| | Larger than a place, not gzip | 422 `invalid_pack`, place left empty |
| | 30 s passed | 502, reason `timeout` |
| | Client gone | The download goes on |
| Flash | Power cut | The old pack or the new one, never a half |
| | Write failed three times | 500 `storage_failed`, place left empty |
| | No usable data partition | 503 `storage_unavailable`, English only |
| Page | Pack missing, damaged, or not an object of texts | English, and Settings still offers to add it |
| Screen | Choice of a newer image that this one does not know | The controller's own text, as today |
| Reset | Factory reset | Languages stay: they hold nothing personal, and the next setup can use them |
| Update | Old pack, no Internet | Old texts, English for the new ones |

## Risks

- Ten languages to keep up to date: each new text needs ten translations before a version. The warning on `main` keeps the daily work fast.
- Quality of the translations: nobody on the project reads the eight others. The texts about safety and limits get a second reading, and the English text is one choice away.
