# Design

## Context

Direction of the owner since 2026-12-15: English in the image, other languages as packs in the data partition. On 2026-12-31: the ten languages, English at the start, three kept at a time, European Portuguese and simplified Chinese, the download by the charger once TLS is there, and the two-line screen translated too. On 2027-01-02: all of them on a 16 MB board, with the same firmware (D2), and **Hungarian** as the eleventh one, on the page and on the screen. Figures and notes older than that day count ten languages, eight on the screen. Reviewed on 2027-01-01 against `main` with the TLS client, the download of updates and the three channels: what this review changed is in the last section, with the safety review and the answers of the owner of the same day.

Crates touched: `api` (codes, routes, admission, address, tested on the host), `nvs-map` (area and format of a place), `firmware/esp32` (download, flash, serving), web UI, publication; `evse-core` and `config` for the two-line screen.

## Facts

| # | Fact | Evidence |
|---|---|---|
| L1 | The page has 1,056 texts, 30 of them for the two-line screen, which the page leaves out | `en.json`, 2027-01-01; `vite.config.ts`, `pageTexts` |
| L2 | Without the French texts the page is about 13,100 B smaller (134,038 to 120,907 B on the prototype with the TLS texts). It has 1,546 B left today under 134,656 B, and `m6-mqtt-tls` needs about 1,575 | `m6-github-update` tasks 0.3, 5.7; `m6-mqtt-tls` C10 |
| L3 | The data partition has 32 sectors of 4 KiB on the 4 MB table, 864 on the 16 MB one. Used: 0 and 1 by the history, 30 by the broker's certificate, the last one by the flash churn of the test images. 2 to 29 are free, and on the 16 MB table 31 to 862 too | `partitions/`; `crates/nvs-map/src/partition.rs`; `certificate.rs`, `CERTIFICATE_SECTOR` |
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
| L19 | Before this change (D7 corrects it): the router awaits the upload and the download in boxes, but their poll frames are in its own. The main stack of an update adds up to 23,408 B of 24,576 B in the release image | `firmware/esp32/src/http.rs`, step 1; `m6-github-update` D5b |
| L20 | The page reloads by itself when `info.build` changes. An image is confirmed about 30 s after its start, and the clock is unset for some seconds | `web-ui/src/lib/connection.svelte.ts`, `createBuildCheck`; `validity.rs`; `sntp.rs` |
| L21 | `Intl.DisplayNames` gives each of the ten names in its own language | Node, 2027-01-01. Chromium, Firefox, WebKit: in 4.2 |
| L22 | The overrun signal is on or off from the last live message. One sent while MQTT is away is lost, and the loss of the broker does not change it | `grid-measurement`, "The overrun signal is on only after a live message" |
| L23 | **The two-line screen cannot show Chinese, Japanese or Korean.** It is an HD44780 or a compatible part, with one byte per character: its fixed set has Latin letters and signs, and, in one of its two usual versions (A00), the narrow Japanese katakana, never kanji, hiragana, Chinese or Korean. Which version is fitted cannot be asked for, and the codes above 127 differ between them: accents too are out. Eight characters can be drawn, but only the controller does it, at its start, for its own signs: no RAPI command draws one | `open_evse/targets/m328p/LCD.cpp:17`; `open_evse/main.cpp:324–405`, `MakeChar`; `rapi_proc.cpp`, `$F0`, `$FP` and `$FB` only; [Hitachi data sheet](https://hamblen.ece.gatech.edu/UP3/HD44780u.pdf), table 4, not reread here |
| L24 | **The Wi-Fi is the last step of the setup**: installer password, password of the setup network, electrical installation, Wi-Fi, end page, restart. The end page opens the home address by itself once it answers. A step can only be left on the home network by a unit that lost its electrical settings | `web-ui/src/App.svelte`, `setupStep`; `EndPage.svelte`; `web-ui` spec, "Setup resumes on a claimed unit" |
| L25 | The setup network stays up after the join as long as a phone is on it, and is off after the restart. `info.network` says both: `station`, `access_point` or `null` | `network` spec, "Provisioning access point starts when the station cannot"; `openapi.yaml` |
| L26 | `release esp32` is 1,562,864 B with `m6-nvs`, for a limit of 1,572,864 B | coordinator, 2027-01-01 |
| L27 | The words of the screen: 30 per language, 336 B in English, 350 in French, 2,125 B for the six others together, all plain ASCII within 16 characters. Chinese, Japanese and Korean have none. They are written by hand in `screen.rs` today, and no check compares them with the files | `web-ui/src/locales/`, counted 2027-01-01; `screen.rs`, `WORDS`, `PROMPTS`, `energy_line`, `change_line` |
| L28 | An update is refused during a charge by `charge_check`: only when the state is recent, the link up and the status `charging`. `heap_now` counts what MQTT holds as free | `crates/api/src/firmware_update.rs:217`; `firmware/esp32/src/http/upload.rs` |
| L29 | The site sends an `ETag` made of a time and the length (`"6b37b075-17d270"`), the same for two ranges answered by two servers | `curl` on `firmware/70edffb/nova-esp32.bin` of our site, 2027-01-01 |

## Decisions

### D1. A pack is the locale file, compressed

`web-ui/src/locales/<code>.json` without the keys `lcd.*`, made compact, then gzip. Codes: `fr`, `es`, `de`, `cs`, `nl`, `it`, `pt`, `zh`, `ja`, `ko`, `hu`. The charger stores it and serves it as it is, with `Content-Encoding: gzip`: it never unpacks it. The browser does, and takes only texts whose key exists in English.

A plural form that English lacks (`.few` in Czech) is taken when English has `.other`, and a pack with no known text counts as failed.

Portuguese is the one of Portugal and Chinese is simplified, until someone asks for another. The page gives `pt-PT` to `Intl` (L4).

*Rejected*: the texts without their keys (5.8 KB less in French), which ties a pack to one exact build: an update without Internet would lose the language.

### D2. As many places as the partition holds, one language less

A place is seven sectors, 28,672 B. **Their number comes from the partition table that the unit has**, read at each start, not from the size of its flash nor from another firmware:

| Data partition | Places | Where | Languages kept |
|---|---|---|---:|
| 128 KB, 4 MB board | 4 | Sectors 2 to 29, after the history | 3 |
| 3.4 MB, 16 MB board | 12 | The same four, then sectors 32 to 87, after the certificate | 11, all of them |
| In between | 4, and one for each 28 KB more | The same | One less than the places |

One place is always spare, for the pack that replaces another one. Twelve is the most that eleven languages need; the 864 sectors of a 16 MB board have room for many more. A new language gets the next number on the flash: the order never changes, and an image that does not know it takes its place for a free one. The first four places do not move: a pack stored before this rule is still there, and an older image finds its own four and sees no other. The last sector of the partition stays free, as on 128 KB. Another entry of the table over the further places leaves the four.

What an older firmware left in these sectors is no pack: a description needs the mark, a known code and source, a length that fits and two right CRCs.

The last 64 B of a place describe the pack: a mark with a format number, the code, the version, **where it comes from** (the site, or an installer, D10), the length, a CRC-32 of the pack and one of the description. So a range of the download is a sector of the place.

To add: once the first range is accepted and starts as gzip, erase the last sector of a free place, then erase and write each sector of the pack, read the whole back against its CRC, write the description, erase that of the former pack of the same language. A power cut at any point leaves the old one or the new one. The free place taken is the next one after the last one written since the start, in turn.

The `config` task reads the descriptions and the CRCs (86 KB at most with three languages, 315 KB with eleven) **once the control loop runs**, one read per turn: the start of the charger does not wait for them. Until then `GET`, `PUT` and `DELETE` answer 503 `busy`, without waiting, and `info` has no `languages`, so the page offers nothing: "not read" is never taken for "none kept". Nothing is erased. If two complete packs of one language are found, the one that has the version of the image wins, else the first; the other counts as a free place. So does a description whose source the image does not know, and so does an installer's until task 10.1 (D10).

**At most one less than the places are listed.** The spare one can hold a complete description too: of an addition left after it was written, or of a pack whose description could not be read at a start before another addition. The start lists the first languages in the order of the places, up to that number, and the next addition erases the descriptions of the other languages that are not listed, before it writes its own. From the write of its description on, an addition is no longer given up for a time limit or a charge: its remaining calls are made, and the answer is 200 once the pack is listed. The former places of a language are erased the oldest first, and the erasing stops at the first failure, so an older pack never outlives a newer one.

The CRC is against a bad flash, not against an attacker: TLS says where the pack comes from.

### D3. The charger downloads, from a code only

`PUT /api/v1/languages/{code}` without a body. The address is `lang/<version>/<code>.json.gz` below the project's site, made of fixed text, the version of the image when it is `vX.Y.Z` or `vX.Y.Z-beta.N`, and a code of the list. Any other build, development ones included, uses `main` in the place of the version, as the help does: a development version leaves the site after two nights (L13), its users must still be able to add a language.

The content is always the project's own, which is why no password is asked: a guest can add a language, not write a text. `DELETE` on the same address removes one.

**What the page is answered.** `PUT` and `DELETE` are sent without a body or `Content-Type`; `PUT` answers 200 once the pack can be read (the page reads no body) and `DELETE` 204, both within 60 s, after which the page gives up. In `info.languages`, `version` is the `info.build` of the image that stored the pack, also for a build whose address says `main`. A refusal is the usual error body, with `reason` on 502 `download_failed`. A change of `languages` sends a new `info` message, as the other members of the document do.

**One version of the file.** The site can be published again between two ranges, with the same size. The first answer's `ETag` is kept, as its CRC-32, and a range with another one, none or two ends the download with 502 `download_failed`, `http`. The local site of the emulator tests must send on every 206 an `ETag` that stays for one content and changes with it.

**No try again in the firmware.** A pack is 5 ranges. The first failure ends the request with its reason. `Range`, `Site::range`, `read` and `within` of the update serve both; `Attempts`, the hold, the PIN and the slot stay with the update.

At most 10 downloads in an hour, for the flash and for MQTT, each one counted **when it is admitted, before the name is looked up**: neither cuts of MQTT nor slow names can be asked for without end. Then 409 `too_soon` with the time left, which exists already. A refusal at the admission does not count, and a removal needs an addition before it. Wear: an addition and a removal erase the last sector of a place twice. 10 an hour without end would wear one place in 7 months (100,000 erases, the usual figure of these chips); in turn, 14 months with two free places, 28 with four.

### D4. MQTT leaves for the time of the download, never during a charge

There is no socket for both (L9), and an encrypted session has the only TLS memory. So the session ends in every case, as for an update, with the same token.

**With MQTT enabled, no download while a charge runs** (safety review, accepted by the owner on 2027-01-01). An overrun signal, a meter value, an Off or a lower limit sent during the cut would be lost. The answer is 409 `charge_in_progress`, from the `charge_check` of an update (L28), asked:

| When | Why |
|---|---|
| At the admission, before the name | The user knows at once |
| Just before MQTT's token, in the same step | The name may take 10 s |
| While the download runs, where it looks for a restart (every 250 ms) | A car may be plugged in meanwhile: the download ends and MQTT comes back |

Without MQTT nothing can be lost: a language can be added at any time. A removal and a reading never touch MQTT.

**Order.** Refusals of the admission, memory included; counted; name of the site; restart, charge and MQTT's token in one synchronous step (`LanguageJob::start`, where the 30 s start); memory; connection. On any end: socket, memory, then the token. A house without Internet never loses its session for a language. The token is taken without MQTT too: MQTT could be enabled meanwhile.

**Memory.** At the admission, the free heap and what MQTT holds must cover the whole need, as `heap_now` does for an update: a request that cannot succeed does not cut the session. The memory is taken once MQTT has given its own back. If something else took it in between, or an allocation of the connection fails, the answer is 502 `download_failed` with the reason `memory`, and MQTT comes back: the one refusal that costs a cut, and it was counted. Not `busy`, which the page asks again: one press could cut MQTT 7 times and use 7 of the 10 admissions.

| | Bytes |
|---|---:|
| Free, two event streams, MQTT gone (L15) | 93,180 |
| Connection 10,240, sector 4,096, request about 3,000 (estimate) | about 17,300 |
| **Left**, against `HEAP_RESERVE_BYTES`, 57,496 (L16) | **about 75,800** |

With the access point up it does not fit (L17): 503 `busy`. That is why nothing is offered until the restart that ends the setup (D6).

**Time.** 30 s from the token, looked at before each range and before each flash call, until the description of the new pack is written (the few calls left then go to their end, D2): a flash call under way ends. So MQTT is away 30 s at most plus its reconnection, which starts within 2000 ms. An update is refused for 10 s more at worst, the time of the name.

**Measured in the emulator, 2027-01-02** (6.2; esp32s3, L2 only, chain with a vehicle). Overrun signal and Off over MQTT while a language is asked for in a loop during a charge (about 90 refusals): 6 A after 10.3 s for a delay of 10 s, `$FS` after 185 ms, no session ended. A charge that starts during a download: MQTT connects within 11 ms of the refusal. A silent site ends after 10.7 s with `timeout`, the limit of the connection's step, well inside the 30 s. A name that is not found: `dns`, the session stays.

*Rejected*: a 13th slot, so that a clear session stays: 352 B of static RAM that the unit no longer has (L14), and nothing gained with an encrypted session.

### D5. After an update

The page does it, not the charger. A page that runs in a kept language whose version is not `info.build` asks for it with the same `PUT`, once per load, when no charge runs. Until then, and without Internet, the old pack goes on: new texts are in English, the others stay. An English text that changes gets a new key unless it means the same (D8), so an old translation never says something else.

So the charger still contacts nobody by itself, a language that nobody reads any more is not downloaded, and there is no state machine in the firmware.

### D6. The page

**Placeholders.** When a pack is read, a text whose `{placeholders}` are not those of the English one is left out, so English is shown: a value is never missing from a sentence.

**Start.** The page wants the language stored by this browser, else the browser's own if it is one that Nova can keep. If it is not English, it asks the charger for the pack behind the loading screen, 3 s at most, then starts in English.

**Offer.** When the wanted language is not kept, a bar above the page has two buttons, `Français` and `English`. Nothing else is written there: each name is in its own language, from the browser (L21), so there is no text to translate. `Français` has the charger add it, then the page changes. `English` stores English, and the bar never comes back. This one piece serves the first use, the update from an image that had French inside, and a language removed from another phone.

**When** (owner, 2027-01-01): the setup is in English up to the choice of the Wi-Fi, and the offer comes as soon as the charger is on the home network. The Wi-Fi is the last step (L24), so nothing of the setup is left to do after it: the offer is on top of the first page of the home address, where the end page leads by itself. The rule is one line: the page is opened while `info.network` has a `station` and no `access_point` (L25). It also holds if a step of the setup is continued on the home network: the bar is above it.

| Case | What the page does |
|---|---|
| End page, charger just connected | No offer yet: the setup network is still up for this phone, and the memory is short (L17). The button of this page restarts Nova, which solves both |
| Charger on the Wi-Fi without Internet | The offer is there, since nobody knows yet. Pressed, it shows that it tries, and says after 60 s that the charger cannot reach Internet: without Internet it never got the time, so the answer is `clock_not_set`, as in the first seconds of any start. If the time was known before Internet went, `dns` comes within 10 s. Every page works in English, before, during and after; the bar comes back at the next load until `English` is pressed |
| Phone not yet back on the home Wi-Fi | The end page waits for the home address, as today, and says after 60 s where to go. Nothing is asked about the language. The offer comes at the first opening, from any device, whenever that is |
| Wi-Fi step skipped, charger on its own network | English, no offer |
| Language kept from before a factory reset | The setup itself is in that language, without a download |

**Adding.** One function for the offer, Settings and D5. While the answer is `busy`, `clock_not_set` or `image_not_confirmed`, it asks again every 10 s for 60 s: these end by themselves after a start (L20). On `charge_in_progress` it says in one short text to try again after the charge. The page can be used meanwhile. Any other refusal is said at once, or not at all for D5. It does not use the queue that serves the other requests, which a download would block.

**Settings.** The list that exists holds the names of all the languages. Picking one that is not kept adds it. Each language that is kept has a button to remove it, always shown. When the charger answers that it is full, the page says to remove one first: it knows no number of its own. Nothing tells that a pack is of a former version: the page sees to it.

### D7. Memory, flash and static RAM

The request and its answers run in a box of their own, as the update does, so that the connection tasks do not grow. `GET` reads the flash through the `config` task, by pieces of 2,048 B, and sends each one. The buffer belongs to the request, on the heap; it goes to the `config` task by value and comes back with the answer, as `ota::Block`: no reference into a future that may end.

The `config` task gets one more place where a single flash call may be waiting, looked at after every setting, mode, meter, history and certificate step and before the update's. It is woken by `CONFIG_WAKE`, without a new arm in its `select`. `ConfigManager` does not know the packs.

**One flash call is one sector erased, 1,024 B at most written (`OTA_CHUNK`), or one piece read.** The bound of an Off is measured on that (6.2), not assumed: a store that collects already takes 852 to 884 ms on the board (`m6-tls-client` D1b), which leaves no room for a guess of 1,000 ms.

**Sharing the place.** Two readers and a download may want it at once. Whoever asks holds an async lock for one call, from the request to its answer, then gives it back while it sends or receives: the calls mix, and nobody waits for more than one call of each other. A call is always waited for to its end, outside of any time limit or `select`, so an answer never reaches another request. Each read names its pack: the `config` task first looks, in the same turn, that the place still holds it. Otherwise the connection is cut, which a browser reads as a failure, never as a shorter text.

**Static RAM: 512 B at most**: the list of the packs, the place for one call and its lock are on the heap, as the mailbox of the update. The classic image is at its floor (L14): each firmware task takes what it adds from `MAIN_BYTES`, for both image kinds, and writes the figure in `heap.rs`. 512 B less heap leave about 3,000 B over the limit of 73,728 B with an encrypted session (L15). **Stop**: above 512 B, or if the update's stack passes 24,576 B with the new branch of the router (L19), before the rest is written (tasks 3.1).

**Probe, 2027-01-01** (tasks 3.1): the routes answer `busy` from a box of their own, and the `config` task holds the place for one flash call, on the heap, with `Packs::perform` in its future. Read from the linked images, not run.

| Main stack, 32,768 B at least | `release esp32` | `test esp32` | `test esp32s3` |
|---|---:|---:|---:|
| `main` | 32,784 | 32,768 | 85,144 |
| Branch before the probe, table of screen words (D11) | 32,352, no link | 32,336, no link | 84,712 |
| Probe, one text per language | **32,896** | **32,896** | 85,272 |

The probe takes 16 B of static RAM. `MAIN_BYTES` is unchanged: the screen words give back more. Stack of an update: the router's frame grows by 16 B in the release image and by none in the test one, so D5b gives 23,424 and 23,536 B, of 24,576. The poll of a route's future is inlined in that frame: what 3.3 adds there is added to an update too, and counted again.

**Written, 2027-01-01** (tasks 3.2 to 3.4). First, the route of a language was polled in the frame of the router, as the update: 25,184 B for a language, over the limit, and 23,984 B for an update. That frame is 5,488 B, and neither needs it. So both now have their own poll function **beside** the router's and not under it: `apart` in `http.rs` makes the boxed future, `OwnFrame` keeps its poll out of the caller. Every other request stays as it was, about 220 B deeper.

| Stack up to the signature check, `release esp32`, in bytes | Update before | Language before | **Update** | **Language** |
|---|---:|---:|---:|---:|
| Start of the chip, HTTP task | 208 | 208 | 208 | 208 |
| HTTP connection, `picoserve` | 1,152 | 1,152 | 1,488 | 1,488 |
| Router | 5,488 | 5,488 | 0 | 0 |
| Route, polled | in the router | 1,200 | 2,640 | 1,040 |
| `secure` and `Connection::handshake` | 368 | 368 | 320 | 320 |
| Handshake, chain of three up to an RSA 4096 authority (`m6-tls-client` D5) | 16,768 | 16,768 | 16,768 | 16,768 |
| **Total**, 24,576 at most | 23,984 | 25,184 | **21,424** | **19,824** |

`download.rs` and `upload.rs` have the same gain. The deepest other request, MQTT's settings stored, adds up to 21,520 B (21,296 before). `/debug/tls` of the test images stays under the router: about 24,030 B, 270 more than before, so its reading on the board is no longer that of an update.

**With the newer `embedded-tls` and the encrypted session of MQTT** (`m6-mqtt-tls` 3.2, 2027-01-02, `release esp32`): 21,712 B for an update and 20,576 B for a language. P-384 is now the deepest signature (17,008 B from the handshake on, 16,768 in this table), and the route of a language takes 1,504 B. The box of the handshake is 1,712 B, counted as such in the need of a language: 16,048 B.

| | `release esp32` | `test esp32` | `test esp32s3` |
|---|---:|---:|---:|
| Main stack, 32,768 B at least, `MAIN_BYTES` unchanged | 32,912 | 32,832 | 85,208 |
| Read in the emulator, site under RSA (two signatures, not three) | | | language 18,960, 24,272 before; update 20,632, 23,056 before; 21,296 at most with event streams and an Off |

**Every language on 16 MB, 2027-01-02** (12.2, 12.5). The list is as long as the area has places, and the requests borrow from it instead of copying it: no record had to be made smaller.

| | Before | One place more than the languages | With Hungarian |
|---|---:|---:|---:|
| Image, `release esp32` (limit 1,671,168 B) | 1,589,200 | 1,590,480 | 1,590,992 |
| Image, `test esp32` | 1,640,016 | 1,641,200 | 1,641,728 |
| Main stack, `release esp32` (32,768 B at least) | 32,848 | 32,832 | 32,848 |
| Main stack, `test esp32` | 32,784 | 32,784 | 32,784 |
| Stack up to the signature check, a language (24,576 B at most); an update is unchanged | 20,576 | 20,736 | 20,576 |
| Heap of the two lists, calculated: 4 MB board, 16 MB board | 512 | 512, 1,408 | 512, 1,536 |
| Reads at the start, packs of 21,134 B: 4 MB board, 16 MB board | 37 | 37, 121 | 37, 133 |

In the emulator (esp32s3, 16 MB image, packs of 23 KB): every language is listed 679 ms after the start, 548 ms after the first command to the controller, for 617 ms with two packs. Free heap with all of them: 86,720 B.

The time on a board is not measured: the emulator does not wait for the flash. Until the list is ready the charger runs, and a request on a language is answered `busy`.

**Off and memory, 2027-01-02** (6.2; esp32s3 emulator, without MQTT, during a charge; `test_languages_off.py`).

| Off, from before the command to the stored record | Two cores | One core |
|---|---:|---:|
| By the store that collects, at the first range | 708 ms | 681 ms |
| At the middle range, at the last one | 71, 86 ms | 84 ms (last) |
| Four slow readers, two event streams and a download at once | at most 966 ms (stamped up to 1 s early) | not run |
| RAPI gap, worst | 1,035 ms | 1,025 ms |

All under the 2000 ms of the spec, which is kept: the board's collecting store alone is 852 to 884 ms (8.2). The seven connections of the station are all taken in the last case: an Off over HTTP is refused at connect until one is free, 5.2 s here, as for any request; the 2000 ms count from when the charger receives it.

| Heap of that case, in bytes | |
|---|---:|
| esp32s3: free with two event streams, at rest | 74,868 |
| esp32s3: lowest, everything at once (two runs) | 36,188 to 38,236 |
| Taken, at most | 38,680 |
| **Classic board, calculated**: 93,180 (L15) less that | **54,500** |
| Main stack, of 85,144 | 20,632 |

The calculated figure is 3,000 B under `HEAP_RESERVE_BYTES`: the reserve is counted when a download is admitted, and readers that come later are not refused. It is 21,700 B over the HTTP floor. No store collected at that low point. To be looked at on the board (8.2). On the emulated esp32s3, which has less free heap than the classic board, two event streams alone leave 74,868 to 80,352 B for 73,624 B needed plus the request: a language asked for then is at times refused `busy`, MQTT staying.

### D8. Translations

The files are translated from the English and the French texts, then read again by a second pass that sees the screen. Corrections by users come as GitHub issues. `web-ui/scripts/locales.mjs` checks each file: known keys only, the same `{placeholders}`, every plural form of the language, no HTML, and for `lcd.*` plain ASCII within the columns.

**Meaning.** An old pack may serve a newer image (D5), so the same check compares `en.json` with the one of the highest version tag and fails on a text that changed under the same key, unless `web-ui/scripts/reworded.json` holds that key with the new text: somebody has then said that the old translations still fit. Before the first version there is nothing to compare. The `ui` job reads the history with its tags; a checkout without them fails rather than passes.

The first version of the ten files was made on 2026-12-31 by one agent per language, then read again by another one, with the sensitive texts translated back into English. Left to native speakers: in Czech, Nova declined or not; in Korean, the double particles after a value; in Italian and Spanish, `connettore` and `conector` for the plug of the cable.

A missing text is a warning on `main`, where texts change every day, and refuses a beta or a stable version. So the last step before a version is to complete every file.

### D9. Publication

`tools/release.sh site` adds, beside `firmware/`:

| Address | Made from |
|---|---|
| `lang/v1.2.0/fr.json.gz`, and so on | The files at the tag, **for every version tag**, a withdrawn version included |
| `lang/main/fr.json.gz`, and so on | The files of `main` at the time of the run |

Ten packs weigh 200 KB, so keeping all versions costs nothing (1 GB of site), and a charger that stays on an old version can still add a language. The release pages, the artifacts and the images do not change, and nothing has to be remembered: the site stays made from its sources. It needs the whole history in `site.yml`, and the Node of the runner.

**`latest.json` does not change**: one more key and the development versions already installed would say that they cannot check for updates (L12). The site is deployed in one go, so the packs of a version are there with its name.

`release.yml` runs `locales.mjs --complete` on the commit of the version, before the toolchain.

### D10. After the first beta: the browser as the way out

Until this exists, a charger without Internet is in English (owner, 2027-01-01).

When the charger answers that it cannot reach the site, or has no clock, the page offers to do it: it reads the same file from the same site, and sends it to `PUT /api/v1/installer/languages/{code}`. This route takes a body, so it needs an installer session. It takes no TLS, no clock, and leaves MQTT alone, so it also works during a charge.

Its text is the installer's, not the project's. The description says so from the first format (D2), and the first beta reads such a pack as a free place. **A factory reset removes it**: at the start of a unit that has no installer password yet, the packs of an installer are erased before any is listed, and from the order of the reset to the restart none is served. So the order of the reset in `config` does not change, and a power cut in its middle leaves nothing behind.

### D11. The two-line screen, in the first beta

The translations are written (L27), so the screen gets its languages at once (owner, 2027-01-01): English, French, Spanish, German, Czech, Dutch, Italian, Portuguese, and Hungarian since 2027-01-02. Chinese, Japanese and Korean homes read it in English: the part cannot show their characters (L23).

- **One file per language**: the words are the keys `lcd.*` of the page's files. `evse-core` gets a small `build.rs`, which reads their files and writes the tables; `serde_json` runs on the build machine only; the lock file of the firmware, which is its own, gains it. The words leave `screen.rs`, where they are a second copy today. A word that is missing, not plain ASCII or too wide stops the build, on `main` too: a new word of the screen comes with all its translations.
- **In the image, not in the packs**: the screen keeps its language without Internet, after an update, and with any three packs.
- Plain ASCII: accents dropped, `ae`, `oe`, `ue` in German. Every language but English writes a decimal comma.
- **The words stay in flash**: one `static` text per language, a word on each line. Never a `match` on the language, whose table would be put in RAM (L11), nor a table of words: each word of 4, 8 or 16 bytes is then a merged constant, in RAM too (440 B of `.data` measured on 2027-01-01, and neither classic image linked).
- `DisplayText` gets six more values, 3 to 8 in the record. An image that does not know one reads it as the controller, as today.

The choice stays apart from the page's: the screen is one for the house, the page is each browser's. The page only proposes its own language, or English for the three others, which are not in the list. Its names come from the browser (L21), as in Settings.

*Rejected*: the screen's words read from the packs. The charger does not unpack them, so a second, plain part would be needed, and a removed pack would change the screen, to save 4 KB.

### D12. Room in the image

`release esp32`, estimates but for the first two lines and the words; 3.1 and 9.1 correct them:

| | Bytes |
|---|---:|
| With `m6-nvs`, before this change (L26) | 1,562,864 |
| French texts of the page out (L2) | − 13,100 |
| New code of the page: offer, Settings, waits, placeholders | + 1,500 to 2,000 |
| Routes, download, flash, serving | + 6,000 to 9,000 |
| Words of the screen: 2,125 B of letters, 1,440 B of tables (L27), some code | + 3,600 to 4,000 |
| **After this change** | **1,560,900 to 1,564,800** |
| **Left** under 1,572,864 | **8,000 to 12,000** |

Measured on 2027-01-01: `main` 1,562,912 B; the branch with the page and the screen words 1,556,672 B, 1,555,184 B with one text per language (D11); with the probe of 3.1 (4,448 B: routes, refusals, one flash call) **1,559,632 B, 13,232 B left**.

**With 3.2 to 3.4, same day: 1,582,112 B, 9,248 B over the limit of that time** (1,581,584 B with the stack corrected, D7, and the remarks of the reviews). The firmware of the group takes 26,928 B with the probe, not 6,000 to 9,000. No part stands out: the route with its download 9,800 B, the connection shared with the update about what it was, the place and the read at the start 2,900 B, the admission and the checks 2,400 B, the rest in small pieces. **Owner, 2027-01-01: the limit goes up**, and the charger downloads the languages itself. It becomes 1,671,168 B, 85 % of the 1,966,080 B slot: 89,584 B left for `m6-mqtt-tls` and what follows. The limit is ours, the slot is the hard one. The browser as the way in stays for a charger without Internet, after the first beta (D10). The price is the time of an update, about 1 % longer.

**Merged tree, 2027-01-02: 1,581,984 B, 89,184 B left** under 1,671,168 B (`tools/check.sh`, every job passes).

On the 4 MB dev board, 2027-01-02, by commands, without a controller, MQTT or a browser: `43f4423` installed from the site (95.6 s), then French, Spanish and Japanese downloaded in 1.9, 2.0 and 2.1 s, served byte for byte as on the site in 0.15 s, a fourth one refused (`languages_full`), all three removed. 8.1 and 8.2 stay with the owner.

So the French texts were to pay for the whole change, and no more: the room stays what it was. `m6-mqtt-tls` takes its page texts (1,575 B) and its code from there.

### D13. What the firmware owes (group 3)

The host crates decide; these are the glue's alone (safety review of group 2, 2027-01-01):

| # | Obligation | Checked in |
|---|---|---|
| 1 | The `LanguageJob` is kept until the last flash call has ended, and released before the answer is written: a client that reads slowly holds nothing | 3.3, 3.5 |
| 2 | MQTT's token is released on every end of a download, each failure included | 3.3, 6.1 |
| 3 | Length, `ETag` and `PackRef` of a `GET` come from one `find` | 3.4 |
| 4 | A read that is refused cuts the connection, never ends the body short | 3.4 |
| 5 | The access point opened by the button during a download: the download and the setup network both keep their memory, or the download ends | 3.3, 6.1 |
| 6 | `GET` and `DELETE` asked in a loop, against the time an Off takes to be stored | 6.2 |
| 7 | On the board: RAPI gap and Off during the erases, and real power cuts during an erase | 8.2, before the beta |

How, in `http/languages.rs` and `pack_path.rs`: 1, the job is a value of the function that ends before the answer; 2, the token is the first value of `fetch`, so it drops last; 3, `open`; 4, `Texts`, the connection is reset; 5, `goes_on` ends the download with `busy`.

Shown in the emulator (`test_languages.py`), besides 3 and 4:

| # | Shown | By reading only |
|---|---|---|
| 1 | Any other change is `busy` until the pack is listed, and no sector is erased after that. A reader that stops in the middle holds nothing | Released before the answer is written: an answer fits the buffer of the connection, so a slow client cannot hold it up |
| 2 | MQTT is back after each end: success, cut, each allocation refused, access point, charge. A restart and a reset end in a restart | |
| 5 | The download ends with `busy` 464 ms after the access point, MQTT comes back beside it, and the heap once it closes | |
| Order | No restart of the unit at any end: a 13th socket would be one | Socket, memory, then token: the order of the values in `fetch` |

Each buffer of a sector is allocated fallibly and given to `nvs-map`, which neither allocates nor grows one.

**Self-check of the safety path**, 2027-01-01. No rule of RAPI, current, authorization or energy changes.

1. *Check, then use.* Restart, reset, access point, charge and MQTT's token are one step (`start`), and the same things are looked at before each flash call (`goes_on`). The heap is read right before the allocations, without an `.await`; the box of the handshake comes after the connection, and may be refused.
2. *Awaits.* The name, MQTT leaving, the network, each flash call. A charge, an Off, a restart or the access point may come there, and are seen within 250 ms or after the call or computation under way. Only the holder of the `LanguageJob` changes the packs.
3. *Cancellation.* The client may leave: the request goes on. Everything held is given back by its drop. A dropped flash call is still made, and its answer reaches nobody.
4. *Partial failure.* The description comes last: after a cut at any point, the former pack or the new one, or a free place. A restart waits for the job within its bound.
5. *Time.* One monotonic clock in ms. 30 s from the token; a check at the very end counts as over.
6. *Invariants.* Tested, in `nvs-map` and `api` on the host and in `test_languages.py`, but for what the table above shows by reading only.

## Failure modes

| Step | Event | Result |
|---|---|---|
| Ask | Unknown code | 404, nothing opened |
| | No room for one more: three languages kept on a 4 MB board. On a 16 MB one it does not happen | 409 `languages_full`; the page shows which ones can be removed |
| | No clock, image not confirmed | 409, MQTT stays; the page asks again by itself |
| | Charge running, MQTT enabled | 409 `charge_in_progress`, MQTT stays; the page says to try again after the charge |
| | State of the charger unknown or its link down | Not refused, as an update (L28): Nova can give the controller no order then, received or not |
| | Update running | 409 `update_in_progress` |
| | Another language, restart or factory reset asked, access point up, low memory even with MQTT's | 503 `busy`, MQTT stays |
| | No usable data partition | 503 `storage_error`, English only |
| | Loop on the network | After 10 admitted requests in the hour, failures included, 409 `too_soon` |
| Download | Name not found | 502 `download_failed`, `dns`, after 10 s at most. MQTT never left |
| | Charge that started while the name was looked up, MQTT enabled | 409 `charge_in_progress`, MQTT never left |
| | **Charge that starts during the cut**, MQTT enabled | The download ends with 409 `charge_in_progress` within 250 ms, or after the computation or the flash call under way; MQTT starts to connect within 2000 ms. Until it is back: the caps in force, and the usual fallback for old values |
| | Memory gone once MQTT has left | 502 `download_failed`, `memory`, MQTT comes back; counted; the page does not ask again by itself |
| | The site publishes the file again during the download | 502, reason `http`: the ranges are of one `ETag` |
| | Certificate, cut, 404, silence, 30 s passed | 502 with the reason; the free place stays free, what was kept stays |
| | Larger than a place, not gzip | 502, reason `http`, nothing erased |
| | Client gone | The download goes on |
| | Update asked | Refused `busy` before its PIN, for about 42 s at most: name, token, last call |
| | Restart or factory reset asked | The download ends with `busy`, the place stays free, then the unit restarts. Once the description is being written, the calls left are made first. The restart waits for the whole job, as for a store: 10 s at most, 60 s when nobody asked for it, then it restarts anyway and the start settles what is left (D2) |
| | Off, mode, setting, meter save | Stored before the next flash call of the pack; within 2000 ms, the bound of `tls-client`, to be made smaller by the measure of 6.2 |
| | **Commands sent over MQTT during a cut without a charge**: Off, limit, mode | Lost, as when the broker restarts: Home Assistant shows the charger as unavailable meanwhile, and a later charge follows the former setting. Accepted: 30 s, on a press, or once after an update of Nova, which cuts MQTT itself |
| | Overrun signal sent meanwhile | Lost (L22), without a charge to lower; it counts again at the next message |
| | Meter values, 30 s at most | They age; the usual rule applies |
| Flash | Power cut at any point | The old pack or the new one, never a half |
| | Write, erase or read back failed | 503 `storage_error`, the place stays free; not tried again by itself |
| | A place that cannot be erased | After two failures its description is not erased again before the next start: a removal asked for in a loop does not stop the other core each time. An addition takes another place |
| | The former description cannot be erased | Two packs of one language: the rule of D2, at each start |
| | Sector worn or changed later | The CRC at the start: not listed, and the page offers the language again |
| Serve | Pack replaced or removed while a page reads it | Looked at before each piece: the connection is cut, the page starts in English, the next load has the new one |
| | Long store meanwhile | The page waits, 3 s at most, then starts in English |
| Page | Pack missing, damaged, or not an object of texts | English, and the page offers it |
| | Old pack, new page | Old texts, English for the new ones and for those with other placeholders, until D5 |
| | New pack, older image | Keys that it does not know are left out; D5 brings the right one |
| Update | From an image with French inside | First page in English with the offer on top; one press. Without Internet: English (D10) |
| | Charge running | The old pack until the next load without a charge |
| | New image returns to the former one | The packs are whole: nothing was downloaded before the confirmation |
| | The same on a 16 MB board, to an image from before D2 | That image knows the first four places only. It lists three languages at most; when the four hold a pack each, its next addition erases the fourth one. It never touches the further places: a newer image lists them again |
| Reset | Factory reset | The languages of the site stay: they hold nothing personal, and the next setup uses them. Those sent by an installer go (D10) |
| Site | Text file broken on `main` | The run fails, the site keeps what it has |
| Setup | Charger on the home Wi-Fi, without Internet | English, nothing held back (D6) |
| Screen (D11) | Choice of a newer image that this one does not know | The controller's own text, as today |
| | Word missing in a file | The English one; no version is made of it |

| Always true | Checked in |
|---|---|
| No request leads to another address than those of its version | 2.3 |
| A pack is listed only if every byte of it was read back or checked at the start | 2.2 |
| No flash call for a pack leaves its places: never the history, the certificate nor the last sector | 2.1, 2.2, 12.2 |
| The unit never has 13 sockets: MQTT's memory reads 0 before the socket, which is gone before MQTT's token | 3.3, 6.1 |
| A change of the user never waits for more than one flash call of a pack: one sector erased or 1,024 B written | 3.2, 6.2 |
| With MQTT enabled, its session never ends for a language while a charge runs | 2.3, 6.2 |
| A request that is refused at the admission neither ends MQTT nor looks up a name | 2.3, 6.1 |
| No answer of the flash reaches another request than its own | 3.2, 3.4 |
| A page in a charger of today reads `latest.json` after this change | 5.1 |

## Risks

- Eleven languages to keep up to date: each new text needs as many translations before a version. The warning on `main` keeps the daily work fast.
- Quality of the translations: nobody on the project reads the others. The texts about safety and limits get a second reading, and the English text is one choice away.
- The first setup of a French user is now in English (accepted by the owner). The French guide gives the English labels beside each step.
- The image has 8,000 to 12,000 B left after this change, before `m6-mqtt-tls` (D12).

## Safety self-check of 2027-01-02 (group 12)

| | |
|---|---|
| Check then use | The room is read and the job admitted in the same turn, without an `.await`; the list can only change through the job then held. Each flash address is asked from `PackArea`, which refuses what leaves a place |
| Awaits | None added. The list borrowed for `info` lives only while a document is rendered |
| Cancellation | Unchanged: a call given to the `config` task is always waited for |
| Partial failure | Unchanged, tried again in a further place: after a cut, the former pack or the new one. Without memory for the list, the start tries again at the next turn |
| Time and order | No time compared. The start still comes after the control loop, one read per turn: about 130 turns instead of 40 |
| Invariants | Places inside the partition, never the history, the certificate nor the last sector: tests on each size, property test on both tables |

## What the review of 2027-01-01 changed

| Before | Now | Why |
|---|---|---|
| A clear MQTT session stays connected | It ends too, and never during a charge | **The unit would have reset** (L9); then the safety review |
| The charger refreshes the packs after an update | The page asks for it | No state machine, no contact without a page, no cut of MQTT during a charge |
| Offer at the last step of the setup, in ten languages | A bar with two names, on the first page after it | Memory with the access point up (L17), and it also serves the update from an image with French inside |
| `lang/main` published at each change of a text, three versions kept | At each run of the site, all versions kept | No trigger of its own; old versions keep their languages |
| Reserve of the HTTP floor, 32,768 B | 57,496 B | An Off during a charge keeps its speed (L16) |
| An update ends a download | It waits for its end | 42 s at most, and no code |
| SHA-256, `invalid_pack`, `rate_limited`, `storage_failed`, `storage_unavailable` | CRC-32, errors that exist | Less code; only `languages_full` is new |
| Browser way out: before the beta | After it | D10 |

**Safety review, same day** (two high findings, six medium): no download with MQTT while a charge runs, and a charge ends one (D4); the heap of MQTT counted before it is asked to leave, every admitted request counted (D3, D4); one flash call defined, 30 s counted from the token (D7, D4); source of a pack (D2, D10); texts that change under the same key (D8); how the one place is shared (D7).

**Answers of the owner, same day**: the rule of D4 accepted; a charger without Internet in English for the first beta (D10); the two-line screen in its eight languages in the first beta (D11); the offer as soon as the charger is on the home network (D6).
