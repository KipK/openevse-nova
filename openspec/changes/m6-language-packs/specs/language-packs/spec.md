# language-packs Specification

## Purpose

Languages of the web page that are not in the firmware: how they are published, downloaded by the charger, kept in its data partition, served to the browsers and brought to the version of the firmware after an update.

## ADDED Requirements

### Requirement: English is built in and other languages can be added
The firmware image SHALL hold the English texts of the page and no other language of the page. Nova SHALL accept packs for exactly these codes: `fr`, `es`, `de`, `cs`, `nl`, `it`, `pt`, `zh`, `ja`, `ko` and `hu`.

#### Scenario: New charger
- **WHEN** Nova starts for the first time after a USB installation
- **THEN** the page is in English and works without any pack

#### Scenario: Unknown language
- **WHEN** a client asks to add the language `xx`
- **THEN** the response is 404 and no connection is opened

### Requirement: Nova downloads a language that is asked for
On a request that names a code, Nova SHALL download the pack of that language from the project's site only, over a verified TLS connection: the one of its own version when that is `vX.Y.Z` or `vX.Y.Z-beta.N`, else the one of `main`. The request SHALL carry no address and no text; one with a body SHALL be refused. A redirection SHALL be refused. A failure SHALL end the request without another try, and SHALL change none of the languages kept.

#### Scenario: Language added
- **WHEN** a user without a session asks for `de` and the site answers
- **THEN** the pack is stored, `info` lists `de` with the version of the image, and the page can load it

#### Scenario: Address of a version
- **WHEN** `fr` is asked for on `v1.3.0-beta.2`, on `1a2b3c4` and on `v1.2.0-dirty`
- **THEN** Nova asks for the pack of `v1.3.0-beta.2`, then twice for the one of `main`

#### Scenario: Pack not published
- **WHEN** the site answers 404
- **THEN** the response is 502 `download_failed` with the reason `not_published`, and the languages kept do not change

#### Scenario: Body in the request
- **WHEN** a request to add `de` carries a body
- **THEN** the response is 400 `invalid_body` and nothing is stored

#### Scenario: Silent site
- **WHEN** the site accepts the connection and sends nothing more
- **THEN** the download ends within 30 s with the reason `timeout`, and its memory is freed

#### Scenario: Not a pack
- **WHEN** the site announces 28,609 B, or sends something that does not start as gzip data
- **THEN** the response is 502 `download_failed` with the reason `http`, and no sector is erased

#### Scenario: Client gone
- **WHEN** the browser is closed during the download
- **THEN** the download completes and the pack is stored

#### Scenario: Pack republished during a download
- **WHEN** the site changes the file, keeping its size, between two ranges
- **THEN** the response is 502 `download_failed` with the reason `http`, and the languages kept do not change

### Requirement: As many languages are kept as the board has room for
Nova SHALL keep packs of at most 28,608 B each, over restarts and updates. With one firmware, it SHALL keep up to 3 on the 128 KB data partition of a 4 MB board, and all the languages on that of a 16 MB board: the number comes from the partition table of the unit. A further language SHALL be refused with 409 `languages_full` until one is removed. Replacing one SHALL always be possible. Nova SHALL never list more than that number, whatever an interrupted addition left.

#### Scenario: Fourth language
- **WHEN** on a 4 MB board `fr`, `de` and `it` are kept and a user asks for `es`
- **THEN** the response is 409 `languages_full`, no connection is opened, and the three stay

#### Scenario: All the languages on a 16 MB board
- **WHEN** on a 16 MB board all the languages but one are kept, the last one is added, then one of them again
- **THEN** both are stored, all the languages are listed, and they are all there after a restart

#### Scenario: Packs stored by a former version
- **WHEN** a 16 MB board with three languages is updated from a version that kept three at most
- **THEN** the three are listed, and all the others can be added

#### Scenario: Language replaced with three kept
- **WHEN** on a 4 MB board `fr`, `de` and `it` are kept and `de` is asked for again
- **THEN** `de` is replaced and the three are listed

#### Scenario: Fourth pack left on the flash
- **WHEN** on a 4 MB board with `fr` and `de` kept, an addition of `es` is cut after its description is written, then `it` is added and Nova restarts
- **THEN** `fr`, `de` and `it` are listed

#### Scenario: Restart
- **WHEN** Nova restarts with two languages kept
- **THEN** both are listed and served, and no sector was erased at boot

### Requirement: Only what Nova stored is listed as a language
Nova SHALL NOT take for a pack what another firmware left in the partition. While the start has not read the packs, a request on a language SHALL be answered 503 `busy`, and never as if none were kept.

#### Scenario: Files of the original firmware
- **WHEN** Nova starts for the first time on a partition full of files of the original firmware
- **THEN** no language is listed, and each one can be added

#### Scenario: Asked just after a start
- **WHEN** a kept language is asked for, added or removed before the packs are read
- **THEN** each response is 503 `busy`

### Requirement: A language is replaced whole or not at all
A pack SHALL be listed and served only once it is complete and its checksum is right, which SHALL be verified after it is written and at each start. The former pack of the same language SHALL stay until then. Additions SHALL use the free places in turn.

#### Scenario: Power cut at any point
- **WHEN** power is lost at any point while the pack of `fr` is replaced
- **THEN** after the restart the former or the new pack of `fr` is served, whole, and the other languages are intact

#### Scenario: Damaged pack
- **WHEN** one byte of a stored pack is changed and Nova restarts
- **THEN** that language is not listed, and the page is in English

#### Scenario: Pack replaced while it is read
- **WHEN** `fr` is replaced or removed while a page reads it
- **THEN** the connection is cut before a byte of another pack is sent

#### Scenario: Write that fails
- **WHEN** a sector of a new pack cannot be written or does not read back the same
- **THEN** the response is 503 `storage_error`, and the former pack is still served

### Requirement: Languages follow an update of Nova
A page that runs in a language kept in another version than that of the image SHALL ask Nova for it, at most once per load and only while no charge runs. Until the pack is replaced, the former one SHALL be served. Nova SHALL download no language before its running image is confirmed.

#### Scenario: Update with Internet
- **WHEN** Nova goes from `v1.1.0` to `v1.2.0` with `fr` kept, and a page in French is opened
- **THEN** `fr` is of `v1.2.0` and the page shows it, without any press

#### Scenario: Update without Internet
- **WHEN** Nova is updated by file, the site cannot be reached and a page in French is opened
- **THEN** the page stays in French, with the texts that the former pack does not have in English, and shows no error

#### Scenario: Charge running
- **WHEN** a page in French is opened during a charge and the pack is of a former version
- **THEN** no download starts

#### Scenario: Image not confirmed
- **WHEN** a language is asked for and the running image is not confirmed yet
- **THEN** the response is 409 `image_not_confirmed`, and nothing is opened or erased

### Requirement: A language never holds up the charger
Adding, reading or removing a language SHALL NOT change a current, a pause, a mode or a command. A flash operation for a language SHALL be one sector erased, at most 1,024 B written or at most 2,048 B read, and SHALL start only when no setting, mode, meter, history or certificate write is due.

#### Scenario: Off during a download
- **WHEN** a user sets mode Off at any moment of a download
- **THEN** the Off is stored before the next flash operation of the pack, within 2000 ms, and the charge stops as usual

#### Scenario: Restart asked during a download
- **WHEN** a restart or a factory reset is asked for while a pack is downloaded
- **THEN** the download ends, its place is left free, and the restart follows its usual rules; once the description of the new pack is being written, the few calls left are made first

#### Scenario: Language asked during an update
- **WHEN** a language is asked for while an update of Nova runs
- **THEN** the response is 409 `update_in_progress` and the update goes on

### Requirement: No download with MQTT during a charge
While MQTT is enabled and a charge runs, a request to add a language SHALL be refused with 409 `charge_in_progress`, before the name of the site is looked up and again before the MQTT session ends. A charge that starts during the download SHALL end it with the same answer, unless the new pack is already being described: it is then stored, and the answer is 200. Without MQTT, Nova SHALL accept a language at any time of a charge.

#### Scenario: Charge running
- **WHEN** MQTT is enabled, a car charges and `de` is asked for
- **THEN** the response is 409 `charge_in_progress`, no name is looked up, and the MQTT session stays open

#### Scenario: Overrun signal during a charge
- **WHEN** languages are asked for again and again during a charge, and the overrun signal comes on over MQTT
- **THEN** the signal lowers the charge in its usual time

#### Scenario: Charge that starts during the download
- **WHEN** MQTT is enabled and a charge starts while a pack is downloaded
- **THEN** the download ends within 2000 ms with 409 `charge_in_progress`, its place is left free, and MQTT starts to connect within 2000 ms of that end

#### Scenario: MQTT disabled
- **WHEN** MQTT is disabled, a car charges and `de` is asked for
- **THEN** the pack is stored and the charge does not change

### Requirement: MQTT leaves for the time of a download
The MQTT session, encrypted or not, SHALL end before the connection to the site opens, with the state `yielded`. The download SHALL end within 30 s of that moment, but for a flash operation under way, and a new MQTT attempt SHALL start within 2000 ms of its end if the station has an address. The session SHALL NOT end for a request refused at the admission, nor when the name of the site is not found.

#### Scenario: Meter values by MQTT
- **WHEN** load shedding follows a meter over MQTT, no charge runs and a download takes 30 s
- **THEN** the last value ages, the usual rule for old values applies, and no value is taken as new

#### Scenario: House without Internet
- **WHEN** a language is asked for and the name of the site cannot be found
- **THEN** the response is 502 `download_failed` with the reason `dns`, and the MQTT session stayed open

#### Scenario: Low memory
- **WHEN** the free heap and what MQTT holds cannot cover the download beside what a store of the settings needs to keep its speed
- **THEN** the response is 503 `busy`, and the MQTT session stayed open

#### Scenario: Memory taken meanwhile
- **WHEN** the memory was there at the admission and is missing once the MQTT session has ended
- **THEN** the response is 502 `download_failed` with the reason `memory`, nothing is written, MQTT comes back, the request counts among the 10 of the hour, and the page does not ask again by itself

#### Scenario: Command sent during the cut
- **WHEN** no charge runs, and the overrun signal and a mode Off are sent over MQTT during the download, then again once MQTT is back
- **THEN** Nova acts on the second ones

### Requirement: Downloads are bounded
Nova SHALL admit at most 10 requests to add a language per hour, all clients together, and SHALL refuse the next ones with 409 `too_soon` and the seconds left. A request SHALL count from its admission, before the name of the site is looked up, whatever its end; one refused at the admission SHALL NOT count.

#### Scenario: Loop on the network
- **WHEN** a client adds and removes a language without pause
- **THEN** the eleventh addition within the hour gets 409 `too_soon`, no connection is opened and no sector is erased

#### Scenario: Names that fail
- **WHEN** ten admitted requests ended because the name of the site was not found
- **THEN** the eleventh within the hour gets 409 `too_soon` without a lookup

### Requirement: Packs stay in their own sectors
Packs SHALL use only the places that the size of the data partition gives them, and SHALL never write the sectors of the session history, that of the broker's certificate, nor the last sector of the partition. When the partition is missing, too small or overlaps another one, Nova SHALL answer 503 `storage_error` and work in English.

#### Scenario: History, certificate and languages
- **WHEN** languages are added and removed until each place was used
- **THEN** the session history and the broker's certificate are unchanged

#### Scenario: Partition with other data
- **WHEN** the partition holds a file system of the original firmware
- **THEN** no language is listed, and the first one is added after an erase of its own place only

### Requirement: A factory reset keeps the languages of the site
A factory reset SHALL leave the packs downloaded from the site in place. Nova SHALL keep with each pack whether it came from the site or from an installer, and SHALL NOT list a pack whose origin it does not know.

#### Scenario: Setup after a reset
- **WHEN** a charger with `fr` kept is reset to factory settings and a phone in French opens its page
- **THEN** the setup is in French

### Requirement: Every pack is checked before it is published
The project check SHALL fail when a language file has a key that English does not have, a text without the same placeholders as the English one, a plural without every form of its language, an HTML tag, or more than 28,608 B once compressed. A missing text SHALL be reported on `main` and SHALL refuse a beta or a stable version.

#### Scenario: Placeholder lost
- **WHEN** the Czech text of a limit does not hold `{current}`
- **THEN** the check fails and names the key

#### Scenario: Missing text in a version
- **WHEN** `v1.0.0-beta.1` is asked for on a commit where a text is missing in Korean
- **THEN** nothing is built, no tag exists, and the same version can be asked for again

### Requirement: A text that changes its meaning changes its key
The project check SHALL fail when an English text differs from that of the same key in the highest version tag, unless the change is listed with its new text as one that leaves the translations right. It SHALL fail when it cannot read the version tags.

#### Scenario: Text changed under the same key
- **WHEN** a text says "Maximum per phase" in the last version and "Maximum for the house" on `main` under the same key
- **THEN** the check fails and names the key

#### Scenario: Typing error corrected
- **WHEN** the key is listed with the corrected text
- **THEN** the check passes, and fails again if that text changes once more

### Requirement: An installer can send a pack
With an installer session, Nova SHALL accept a pack in the body of a request, without a connection to the site, without the time and without ending MQTT. It SHALL give it the version of the image that runs. A pack that is larger than 28,608 B SHALL be refused with 413 `body_too_large`, and one that does not start as gzip data with 400 `invalid_body`, before any erase.

#### Scenario: Network without Internet
- **WHEN** the charger cannot reach the site and an installer sends the pack of `it`
- **THEN** the pack is stored and `info` lists `it`

#### Scenario: Without a session
- **WHEN** a client without a session sends a pack
- **THEN** the response is 401 `unauthorized` and nothing is written

#### Scenario: Body that stops
- **WHEN** the connection is cut in the middle of the body
- **THEN** the former pack is still served and the place is free

### Requirement: A factory reset removes the packs of an installer
After a factory reset, Nova SHALL neither list nor serve a pack sent by an installer, also when power was lost during the reset.

#### Scenario: Pack of a former owner
- **WHEN** `it` was sent by an installer, `fr` came from the site, and the charger is reset to factory settings
- **THEN** after the restart only `fr` is listed, and `it` does not come back once the unit has a new password
