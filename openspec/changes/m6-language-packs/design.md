# Design

## Context

Direction of the owner since 2026-12-15: English in the image, other languages as packs in the data partition. On 2026-12-31: the ten languages, English at the start, three kept at a time, European Portuguese and simplified Chinese, the download by the charger once TLS is there, and the two-line screen translated too. Reviewed on 2027-01-01 against `main` with the TLS client, the download of updates and the three channels: what this review changed is in the last section.

Crates touched: `api` (codes, routes, admission, address, tested on the host), `nvs-map` (area and format of a place), `firmware/esp32` (download, flash, serving), web UI, publication. `evse-core` and `config` only for the screen, after the first beta.

## Facts

| # | Fact | Evidence |
|---|---|---|
| L1 | The page has 1,056 texts, 30 of them for the two-line screen, which the page leaves out | `en.json`, 2027-01-01; `vite.config.ts`, `pageTexts` |
| L2 | Without the French texts the page is about 13,100 B smaller (134,038 to 120,907 B on the prototype with the TLS texts). It has 1,546 B left today under 134,656 B, and `m6-mqtt-tls` needs about 1,575 | `m6-github-update` tasks 0.3, 5.7; `m6-mqtt-tls` C10 |
| L3 | The data partition has 32 sectors of 4 KiB on the 4 MB table, 864 on the 16 MB one. Used: 0 and 1 by the history, 30 by the broker's certificate, the last one by the flash churn of the test images. 2 to 29 are free | `partitions/`; `crates/nvs-map/src/partition.rs`; `certificate.rs`, `CERTIFICATE_SECTOR` |
| L4 | Texts are looked up by key: the language, then English, then the key. Plural forms already follow `Intl.PluralRules`. `pt` there means Brazil (0 is singular), `pt-PT` Portugal | `web-ui/src/lib/i18n.svelte.ts`; Node, 2027-01-01 |
| L5 | No text is ever inserted as HTML | no `{@html}` in `web-ui/src` |
| L6 | The language is a choice of each browser, in its own storage, and is stored only when the user picks one in Settings. A French browser that never did has nothing stored | `web-ui/src/lib/prefs.ts`; `i18n.svelte.ts`, `setLang` |
| L7 | A TLS connection takes 10,240 B of buffers, a box of 1,776 B during the handshake, and its state in the caller's future (1,296 B). One at a time, and it needs the clock | `firmware/esp32/src/tls.rs`, `MEMORY_BYTES`; `m6-tls-client` D4, D7 |
| L8 | Pages serves a `.gz` file by ranges, as `application/gzip`, **without `Content-Encoding`**, also to a client that accepts gzip, and lets any page read it. So `Range::answer`, which refuses an encoding, accepts it, and a browser that fetches it gets the compressed bytes | `curl` on a `.dat.gz` of another project's site, 2027-01-01; `crates/api/src/firmware_update/site.rs`. To be seen once on our own site: tasks 5.2 |
| L9 | **The station's network stack has 12 socket slots, all counted. MQTT's is the one that a TLS connection takes over. One socket more resets the unit** | `firmware/esp32/src/net.rs:33`; `m6-tls-client` A28 |
| L10 | The ten packs are 18,697 to 20,537 B with gzip, without the screen's words; the largest is Japanese. 25 texts are still missing in nine of them | `locales.mjs` and its compression, 2027-01-01 |
| L11 | The words of the screen are `static` tables: a `match` would put them in RAM, as the ESP32 linker script does with the tables that the compiler makes of one. English and French today | `crates/evse-core/src/screen.rs`, `WORDS` |
| L12 | A page already in a charger refuses `latest.json` as soon as one of its values is not a version | `web-ui/src/lib/releases.ts`, `readLatest` |
| L13 | The site is made again whole by `tools/release.sh site`, on `main`, from the releases and the runs. It keeps the images of two versions of each channel. A version tag can be neither moved nor deleted, even when its release is | `tools/release.sh`; `m6-github-update` B20, D1b |
| L14 | `release esp32` has its main stack at exactly its floor of 32,768 B once `m6-nvs` is in, and about 10,200 B of image left | coordinator, 2027-01-01, branch not merged yet |
| L15 | Free heap with two event streams on the classic board: 93,180 B without MQTT, 86,724 B with a clear session, 77,236 B calculated with an encrypted one, for a limit of 73,728 B once connected | `m6-mqtt-tls` C8, D7 |
| L16 | `HEAP_RESERVE_BYTES`, 57,496 B, is what must stay free for an Off to be stored at its usual speed. The lower figure of a held update is only for a controller that sleeps | `firmware/esp32/src/ota.rs:102–112` |
| L17 | While the access point runs, the emulated unit has 71,500 to 73,200 B free at rest, without a page open | `m6-ap-memory` tasks 2.2 |
| L18 | The `config` task alone calls the flash, on core 0, one call per turn, after every setting that is due. Reads too: no HTTP answer reads the flash today | `firmware/esp32/src/flash.rs`, `config_task.rs` |
| L19 | The router awaits the upload and the download in boxes, but their poll frames are in its own. The main stack of an update adds up to 23,408 B of 24,576 B in the release image | `firmware/esp32/src/http.rs`, step 1; `m6-github-update` D5b |
| L20 | The page reloads by itself when `info.build` changes. An image is confirmed about 30 s after its start, and the clock is unset for some seconds | `web-ui/src/lib/connection.svelte.ts`, `createBuildCheck`; `validity.rs`; `sntp.rs` |
| L21 | `Intl.DisplayNames` gives each of the ten names in its own language | Node, 2027-01-01. Chromium, Firefox, WebKit: in 4.2 |
| L22 | The overrun signal is on or off from the last live message. One sent while MQTT is away is lost, and the loss of the broker does not change it | `grid-measurement`, "The overrun signal is on only after a live message" |

## Decisions

### D1. A pack is the locale file, compressed

`web-ui/src/locales/<code>.json` without the keys `lcd.*`, made compact, then gzip. Codes: `fr`, `es`, `de`, `cs`, `nl`, `it`, `pt`, `zh`, `ja`, `ko`. The charger stores it and serves it as it is, with `Content-Encoding: gzip`: it never unpacks it. The browser does, and takes only texts whose key exists in English.

Portuguese is the one of Portugal and Chinese is simplified, until someone asks for another. The page gives `pt-PT` to `Intl` (L4).

*Rejected*: the texts without their keys (5.8 KB less in French), which ties a pack to one exact build: an update without Internet would lose the language.

### D2. Four places, three languages

The four places follow the history: sectors 2 to 29, seven sectors each, 28,672 B. The last 64 B of a place describe the pack: a mark with a format number, the code, the version, the length, a CRC-32 of the pack and one of the description. So a range of the download is a sector of the place. The same numbers on both flash sizes.

To add: once the first range is accepted and starts as gzip, erase the last sector of a free place, then erase and write each sector of the pack, read the whole back against its CRC, write the description, erase that of the former pack of the same language. A power cut at any point leaves the old one or the new one.

At the start the descriptions and the CRCs are read (86 KB at most, time to be noted in 3.2), nothing is erased. If two complete packs of one language are found, the one that has the version of the image wins, else the first; the other counts as a free place.

The CRC is against a bad flash, not against an attacker: TLS says where the pack comes from.

### D3. The charger downloads, from a code only

`PUT /api/v1/languages/{code}` without a body. The address is `lang/<version>/<code>.json.gz` below the project's site, made of fixed text, the version of the image when it is `vX.Y.Z` or `vX.Y.Z-beta.N`, and a code of the list. Any other build, development ones included, uses `main` in the place of the version, as the help does: a development version leaves the site after two nights (L13), its users must still be able to add a language.

The content is always the project's own, which is why no password is asked: a guest can add a language, not write a text. `DELETE` on the same address removes one.

**No try again in the firmware.** A pack is 5 ranges. The first failure ends the request with its reason. `Range`, `Site::range`, `read` and `within` of the update serve both; `Attempts`, the hold, the PIN and the slot stay with the update.

At most 10 downloads in an hour, for the flash and for MQTT, counted when the site is contacted; then 409 `too_soon` with the time left, which exists already. A removal needs an addition before it, so it is not counted. 10 an hour without end would take about two years to wear a place (100,000 erases, the usual figure of these chips).

### D4. MQTT leaves for the time of the download

There is no socket for both (L9), and an encrypted session has the only TLS memory. So the session ends in every case, as for an update, with the same token.

The name of the site is looked up **before**: a house without Internet never loses its session for a language. Then, in this order: MQTT's memory, the memory of the connection and one sector above `HEAP_RESERVE_BYTES` (L16), the connection. On any end: socket, memory, then MQTT's token.

| | Bytes |
|---|---:|
| Free, two event streams, MQTT gone (L15) | 93,180 |
| Connection 10,240, sector 4,096, request about 3,000 (estimate) | about 17,300 |
| **Left**, against 57,496 | **about 75,800** |

With the access point up it does not fit (L17): 503 `busy`. That is why nothing is offered during the setup (D6).

*Rejected*: a 13th slot, so that a clear session stays: 352 B of static RAM that the unit no longer has (L14), and two behaviours to test, for a cut that lasts a few seconds. Also rejected: refusing during a charge, which can last a night.

### D5. After an update

The page does it, not the charger. A page that runs in a kept language whose version is not `info.build` asks for it with the same `PUT`, once per load, when no charge runs. Until then, and without Internet, the old pack goes on: new texts are in English, the others stay. A text whose meaning or placeholders change gets a new key, so an old translation is never shown for it.

So the charger still contacts nobody by itself, a language that nobody reads any more is not downloaded, and there is no state machine in the firmware.

### D6. The page

**Start.** The page wants the language stored by this browser, else the browser's own if it is one of the ten. If it is not English, it asks the charger for the pack behind the loading screen, 3 s at most, then starts in English.

**Offer.** When the wanted language is not kept, a bar above the page has two buttons, `Français` and `English`. Nothing else is written there: each name is in its own language, from the browser (L21), so there is no text to translate. `Français` has the charger add it, then the page changes. `English` stores English, and the bar never comes back. It is not shown during the setup. This one piece serves the first use, the update from an image that had French inside, and a language removed from another phone.

**Adding.** One function for the offer, Settings and D5. While the answer is `busy`, `clock_not_set` or `image_not_confirmed`, it asks again every 10 s for 60 s: these end by themselves after a start (L20). Any other refusal is said at once, or not at all for D5. It does not use the queue that serves the other requests, which a download would block.

**Settings.** The list that exists holds the eleven names. Picking one that is not kept adds it. With three kept, the page says to remove one and shows a button for each: there is no other place to remove a language. Nothing tells that a pack is of a former version: the page sees to it.

### D7. Memory, flash and static RAM

The request and its answers run in a box of their own, as the update does, so that the connection tasks do not grow. `GET` reads the flash through the `config` task, by pieces of the reply buffer, and sends them: no second buffer.

The `config` task gets one more place where a single flash call may be waiting, looked at after every setting, mode, meter, history and certificate step and before the update's. It is woken by `CONFIG_WAKE`, without a new arm in its `select`. `ConfigManager` does not know the packs.

**Static RAM: 512 B at most**, the list of the packs on the heap. The classic image is at its floor (L14): each firmware task takes what it adds from `MAIN_BYTES`, for both image kinds, and writes the figure in `heap.rs`. 512 B less heap leave about 3,000 B over the limit of 73,728 B with an encrypted session (L15). **Stop**: above 512 B, or if the update's stack passes 24,576 B with the new branch of the router (L19), before the rest is written (tasks 3.1).

### D8. Translations

The files are translated from the English and the French texts, then read again by a second pass that sees the screen. Corrections by users come as GitHub issues. `web-ui/scripts/locales.mjs` checks each file: known keys only, the same `{placeholders}`, every plural form of the language, no HTML, and for `lcd.*` plain ASCII within the columns. The first version of the ten files was made on 2026-12-31 by one agent per language, then read again by another one, with the sensitive texts translated back into English. Left to native speakers: in Czech, Nova declined or not; in Korean, the double particles after a value; in Italian and Spanish, `connettore` and `conector` for the plug of the cable.

A missing text is a warning on `main`, where texts change every day, and refuses a beta or a stable version. So the last step before a version is to complete the ten files.

### D9. Publication

`tools/release.sh site` adds, beside `firmware/`:

| Address | Made from |
|---|---|
| `lang/v1.2.0/fr.json.gz`, and so on | The files at the tag, **for every version tag**, a withdrawn version included |
| `lang/main/fr.json.gz`, and so on | The files of `main` at the time of the run |

Ten packs weigh 200 KB, so keeping all versions costs nothing (1 GB of site), and a charger that stays on an old version can still add a language. The release pages, the artifacts and the images do not change, and nothing has to be remembered: the site stays made from its sources. It needs the whole history in `site.yml`, and the Node of the runner.

**`latest.json` does not change**: one more key and the development versions already installed would say that they cannot check for updates (L12). The site is deployed in one go, so the packs of a version are there with its name.

`release.yml` runs `locales.mjs --complete` on the commit of the version, before the toolchain.

### D10. After the first beta

**The browser as the way out.** When the charger answers that it cannot reach the site, or has no clock, the page offers to do it: it reads the same file from the same site, and sends it to `PUT /api/v1/installer/languages/{code}`. This route takes a body, so it needs an installer session. It takes no TLS, no clock, and leaves MQTT alone. Until it exists, a charger without Internet is in English.

**The two-line screen.** Its words are in the same translation files as the page, under `lcd.*` (owner, 2026-12-31), so one file holds a whole language. The build makes the tables of `evse-core` from them, for the eight languages in Latin letters: English, French, and Spanish, German, Czech, Dutch, Italian, Portuguese. The words are in the image and do not depend on a pack, so the screen keeps its language without Internet, after an update and with any three packs. Accents are dropped, German uses `ae`, `oe`, `ue`. Every language but English writes a decimal comma. The tables stay in flash (L11): 1,440 B of pointers and lengths would not fit in RAM.

The choice stays apart from the page's: the screen is one for the house, the page is each browser's. The page only proposes its own language, or English for Chinese, Japanese and Korean, which are not in the list.

Both can wait: the screen speaks English and French today, and a charger that downloads its updates has Internet. Neither changes what the first beta stores.

*Rejected*: the screen's words read from the packs. The charger does not unpack them, so a second, plain part would be needed, and a removed pack would change the screen, to save 4 KB.

## Failure modes

| Step | Event | Result |
|---|---|---|
| Ask | Unknown code | 404, nothing opened |
| | Three languages kept already | 409 `languages_full`; the page shows which ones can be removed |
| | No clock, image not confirmed | 409, MQTT stays; the page asks again by itself |
| | Update running | 409 `update_in_progress` |
| | Another language, restart or factory reset asked, access point up, low memory | 503 `busy`, MQTT stays or comes back |
| | No usable data partition | 503 `storage_error`, English only |
| | Loop on the network | After 10 downloads in the hour, 409 `too_soon` |
| Download | Name not found | 502 `download_failed`, `dns`. MQTT never left |
| | Certificate, cut, 404, silence, 30 s passed | 502 with the reason; the free place stays free, what was kept stays |
| | Larger than a place, not gzip | 502, reason `http`, nothing erased |
| | Client gone | The download goes on |
| | Update asked | Refused `busy` before its PIN, for 30 s at most |
| | Restart or factory reset asked | The download ends with `busy`, the place stays free |
| | Off, mode, setting, meter save | Stored before the next flash call of the pack; within 2000 ms while the connection opens (`tls-client`) |
| | Meter values by MQTT, 30 s at most | They age; the usual fallback applies if they get too old |
| | Overrun signal by MQTT sent meanwhile | Lost (L22), as when the broker restarts; it counts again at the next message |
| Flash | Power cut at any point | The old pack or the new one, never a half |
| | Write, erase or read back failed | 503 `storage_error`, the place stays free; not tried again by itself |
| | The former description cannot be erased | Two packs of one language: the rule of D2, at each start |
| | Sector worn or changed later | The CRC at the start: not listed, and the page offers the language again |
| Serve | Pack replaced while a page reads it | Its sectors are untouched until the next addition writes, which downloads first: whole. Else the texts do not open, and the page is in English |
| | Long store meanwhile | The page waits, 3 s at most, then starts in English |
| Page | Pack missing, damaged, or not an object of texts | English, and the page offers it |
| | Old pack, new page | Old texts, English for the new ones, until D5 |
| | New pack, older image | Keys that it does not know are left out; D5 brings the right one |
| Update | From an image with French inside | First page in English with the offer on top; one press. Without Internet: English (D10) |
| | Charge running | The old pack until the next load without a charge |
| | New image returns to the former one | The packs are whole: nothing was downloaded before the confirmation |
| Reset | Factory reset | Languages stay: they hold nothing personal, and the next setup uses them |
| Site | Text file broken on `main` | The run fails, the site keeps what it has |
| Screen (D10) | Choice of a newer image that this one does not know | The controller's own text, as today |

| Always true | Checked in |
|---|---|
| No request leads to another address than the ten of its version | 2.3 |
| A pack is listed only if every byte of it was read back or checked at the start | 2.2 |
| No flash call for a pack leaves sectors 2 to 29 | 2.1, 2.2 |
| The unit never has 13 sockets: MQTT's memory reads 0 before the socket, which is gone before MQTT's token | 3.3, 6.1 |
| A change of the user never waits for more than one flash call of a pack | 3.2, 6.2 |
| A page in a charger of today reads `latest.json` after this change | 5.1 |

## Risks

- Ten languages to keep up to date: each new text needs ten translations before a version. The warning on `main` keeps the daily work fast.
- Quality of the translations: nobody on the project reads the eight others. The texts about safety and limits get a second reading, and the English text is one choice away.
- The first setup of a French user is now in English. The French guide gives the English labels beside each step.

## What the review of 2027-01-01 changed

| Before | Now | Why |
|---|---|---|
| A clear MQTT session stays connected | It ends too | **The unit would have reset** (L9) |
| The charger refreshes the packs after an update | The page asks for it | No state machine, no contact without a page, no cut of MQTT during a charge |
| Offer at the last step of the setup, in ten languages | A bar with two names, on the normal page | Memory with the access point up (L17), and it also serves the update from an image with French inside |
| `lang/main` published at each change of a text, three versions kept | At each run of the site, all versions kept | No trigger of its own; old versions keep their languages |
| Reserve of the HTTP floor, 32,768 B | 57,496 B | An Off during a charge keeps its speed (L16) |
| An update ends a download | It waits for its end | 30 s at most, and no code |
| SHA-256, `invalid_pack`, `rate_limited`, `storage_failed`, `storage_unavailable` | CRC-32, errors that exist | Less code; only `languages_full` is new |
| Browser way out, screen in eight languages: before the beta | After it | D10 |
