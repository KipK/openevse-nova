# language-packs Specification

## Purpose

Languages of the web page that are not in the firmware: how they are published, downloaded by the charger, kept in its data partition, served to the browsers and brought to the version of the firmware after an update.

## ADDED Requirements

### Requirement: English is built in and ten languages can be added
The firmware image SHALL hold the English texts of the page and no other language. Nova SHALL accept packs for exactly these codes: `fr`, `es`, `de`, `cs`, `nl`, `it`, `pt`, `zh`, `ja` and `ko`.

#### Scenario: New charger
- **WHEN** Nova starts for the first time after a USB installation
- **THEN** the page is in English and works without any pack

#### Scenario: Unknown language
- **WHEN** a client asks to add the language `xx`
- **THEN** the response is 404 and no connection is opened

### Requirement: Nova downloads a language that a user asks for
On a request that names a code, Nova SHALL download the pack of that language made for its own version, or for `main` when it is not a published version, from the project's site only, over a verified TLS connection. The request SHALL carry no address and no text. A redirection SHALL be refused. A request with a body SHALL be refused.

#### Scenario: Language added
- **WHEN** a user without a session asks for `de` and the site answers
- **THEN** the pack is stored, `info` lists `de` with its version, and the page can load it

#### Scenario: Version not published
- **WHEN** the site answers 404
- **THEN** the response is 502 `download_failed` with the reason `not_published`, and the languages kept do not change

#### Scenario: Body in the request
- **WHEN** a request to add `de` carries a body
- **THEN** the response is 400 `invalid_body` and nothing is stored

#### Scenario: Silent site
- **WHEN** the site accepts the connection and sends nothing more
- **THEN** the download ends within 30 s with the reason `timeout`, and its memory is freed

#### Scenario: Client gone
- **WHEN** the browser is closed during the download
- **THEN** the download completes and the pack is stored

### Requirement: An installer can send a pack
With an installer session, Nova SHALL accept a pack in the body of a request, without a TLS connection and without the time. It SHALL give it the version of the image that runs.

#### Scenario: Network without Internet
- **WHEN** the charger cannot reach the site and an installer sends the pack of `it`
- **THEN** the pack is stored and `info` lists `it`

#### Scenario: Without a session
- **WHEN** a client without a session sends a pack
- **THEN** the response is 401 `unauthorized` and nothing is written

### Requirement: Three languages are kept
Nova SHALL keep up to 3 packs of at most 28,608 B each, over restarts and updates. A further language SHALL be refused with 409 `languages_full` until one is removed. Replacing a language SHALL be possible with 3 kept. A pack that is larger, or that does not start as gzip data, SHALL be refused with 422 `invalid_pack`.

#### Scenario: Fourth language
- **WHEN** `fr`, `de` and `it` are kept and a user asks for `es`
- **THEN** the response is 409 `languages_full`, no connection is opened, and the three stay

#### Scenario: Pack too large
- **WHEN** the site or an installer sends 28,609 B
- **THEN** it is refused with 422 `invalid_pack`, and the languages kept do not change

#### Scenario: Restart
- **WHEN** Nova restarts with two languages kept
- **THEN** both are listed and served, and no sector was erased at boot

### Requirement: A language is replaced whole or not at all
A pack SHALL be listed and served only once it is complete and its checksum is right. The former pack of the same language SHALL stay until then.

#### Scenario: Power cut at any point
- **WHEN** power is lost at any point while the pack of `fr` is replaced
- **THEN** after the restart the former or the new pack of `fr` is served, whole, and the other languages are intact

#### Scenario: Damaged pack
- **WHEN** one byte of a stored pack is changed
- **THEN** that language is not listed, and the page is in English

### Requirement: Languages follow an update of Nova
After the first confirmed start of an image of another version, once the time is known, Nova SHALL download again each language kept that is not of its version, at most once per start. Until a pack is replaced, the former one SHALL be served.

#### Scenario: Update with Internet
- **WHEN** Nova goes from `v1.1.0` to `v1.2.0` with `fr` kept, and the site answers
- **THEN** `fr` is of `v1.2.0` without any action of the user

#### Scenario: Update without Internet
- **WHEN** Nova is updated by file and the site cannot be reached
- **THEN** the former pack is served, and Nova tries again only at the next start or when a user asks

#### Scenario: Image not confirmed
- **WHEN** a new image has not been confirmed yet
- **THEN** no language is downloaded or erased

### Requirement: A language never holds up the charger
Adding or removing a language SHALL be possible during a charge and SHALL NOT change a current, a pause, a mode or a command. A write or an erase SHALL start only when no setting, mode, meter or history write is due, one flash operation at a time. An update or a factory reset SHALL end a download. An MQTT session over TLS SHALL end for the time of the download and come back within 2000 ms of its end; an unencrypted one SHALL stay connected.

#### Scenario: Off during a download
- **WHEN** a user sets mode Off while a pack is being written
- **THEN** the Off is stored within 1000 ms and the charge stops as usual

#### Scenario: Meter values by encrypted MQTT
- **WHEN** load shedding follows a meter over an encrypted MQTT session and a download takes 30 s
- **THEN** the last value ages, the usual rule for old values applies, and no value is taken as new

#### Scenario: Update asked during a download
- **WHEN** an installer starts an update of Nova while a pack is downloaded
- **THEN** the download of the pack ends, its place is left empty, and the update starts

#### Scenario: Low memory
- **WHEN** the TLS connection would leave less than the HTTP heap floor
- **THEN** the response is 503 `busy` and nothing is written

### Requirement: Writes are bounded
Nova SHALL accept at most 10 additions and removals of languages per hour, all clients together, and SHALL refuse the next ones with 429 `rate_limited`. The downloads that follow an update SHALL NOT count.

#### Scenario: Loop on the network
- **WHEN** a client adds and removes a language without pause
- **THEN** the eleventh request within the hour gets 429 and no sector is erased

### Requirement: Packs stay in their own sectors
Packs SHALL use only sectors 2 to 29 of the data partition, counted from 0. When the partition is missing, too small or overlaps another one, Nova SHALL answer 503 `storage_unavailable` and work in English.

#### Scenario: History and languages
- **WHEN** languages are added and removed until each place was used
- **THEN** the session history is unchanged

#### Scenario: Partition with other data
- **WHEN** the partition holds a file system of the original firmware
- **THEN** no language is listed, and the first one is added after an erase of its own place only

### Requirement: A factory reset keeps the languages
A factory reset SHALL leave the packs in place.

#### Scenario: Setup after a reset
- **WHEN** a charger with `fr` kept is reset to factory settings and a phone in French opens its page
- **THEN** the setup is in French

### Requirement: Every pack is checked before it is published
The project check SHALL fail when a pack has a key that English does not have, a text without the same placeholders as the English one, a plural without every form of its language, an HTML tag, or more than 28,608 B once compressed. A missing text SHALL be reported on `main` and SHALL fail the build of a version.

#### Scenario: Placeholder lost
- **WHEN** the Czech text of a limit does not hold `{current}`
- **THEN** the check fails and names the key

#### Scenario: Missing text in a version
- **WHEN** a tag `vX.Y.Z` is built while a text is missing in Korean
- **THEN** the build fails and nothing is published
