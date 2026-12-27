## Context

Every route under `/api/v1/installer/` needs a session today, and `/api/v1/schedule` needs none. This change lets the user move that line page by page, except for three pages, and arranges the pages by subject.

"C1" is `m3-cable-current-detection`, "C2" is `m3-controller-installer-tools`. They add the settings of the controller to these pages; the restart of the controller is in C2.

"Open" below means: the page does not ask for the installer password. "Protected" means that it does.

The owner decided the pages, their order, the default, the three pages that are always protected, and what an open page allows (D3, D7) on 2026-12-27.

## Facts

L1 = read in Nova's source or covered by its host tests. "Source" = read in the controller's source, not measured.

| # | Fact | Evidence |
|---|---|---|
| F1 | The routes that this change can open check the session through `InstallerAuth::authorize`; it reads the token only, not the route. The password change and the logout call `Sessions` directly: they always need a session and stay as they are | `api/src/installer_auth.rs:339`, `:367`, `:661`; callers in `installer_path.rs`, `auth.rs`, `console_path.rs`, `wifi_join.rs`, `wifi_scan.rs`, `reset.rs` (L1) |
| F2 | The body of a protected route cannot be read without a witness made by that check | `route.rs`, `Gated`; `auth.rs` (L1) |
| F3 | The upload is answered before the route table: session, then the password again in `Nova-Installer-Pin` | `firmware_update.rs`, `admit`; `installer_auth.rs:573` (L1) |
| F4 | Every request needs an allowed Host. An Origin, when present, must be an allowed name, on any port; `null` is refused. A missing Origin passes (curl) | `guard.rs:74`, `guard.rs:93` (L1) |
| F5 | A write needs `application/json`, the upload `application/octet-stream`; anything else is 415. No CORS header is ever sent, and `OPTIONS` gets 405 | `guard.rs:169`, `firmware_update.rs:476`, `route/tests.rs:864`; `local-api`, "Cross-origin requests are refused" (L1) |
| F6 | Browsers add Origin to every cross-origin request except GET and HEAD without CORS. Those two media types are not allowed without a preflight, which fails without CORS headers | MDN, "Origin" and "CORS", read 2026-12-27 |
| F7 | `Sec-Fetch-Site` is not sent to an address that is not "potentially trustworthy". Plain http on a home network is not, except localhost | W3C Fetch Metadata §3; the second sentence from Secure Contexts, not checked in a browser |
| F8 | The UI cannot be shown inside another site (`frame-ancestors 'none'`) | `api/src/ui.rs:12` (L1) |
| F9 | Nova's access point starts after 60 s without the home Wi-Fi. Its password is `openevse` until it is changed, and again when the stored one is unreadable. The warning `ap_password_default` follows the password in force | `network` spec; `config/src/manager.rs:117`, `:990`, `:1163` (L1) |
| F11 | No answer holds a stored password: only "set or not". But a PUT of `installer/mqtt` without `password` keeps the stored one, **also with another host**, and Nova then sends it to that host | `installer.rs:709`, `mqtt/resource.rs:287`, and `stage_mqtt`, `mqtt/resource.rs:159` (L1) |
| F11b | The three other stored secrets do not have this fault. Wi-Fi: another network needs its password, checked twice. Access point password and installer password: Nova sends them nowhere | `wifi_join.rs`, `admit`, and the check at the take; `Secret<` in `config/src/record.rs` (L1) |
| F12 | A record can hold optional entries. An absent one reads as its default; an invalid one makes the whole record unreadable; an older image drops one that it does not know | `config/src/schema.rs`, "Rules"; `config` spec (L1) |
| F13 | A ninth record would need a wider key set, a new map code and the "not before the image mark" rule | `nvs-map/src/map/check.rs`, `Keys(u8)`, `NOT_REQUIRED`; `map.rs:238` |
| F14 | The credentials record is written only for a new or changed password, and erased last by a factory reset. Unreadable, the unit is in "recovery required" | `installer_auth.rs`; `manager.rs`, `RESET_ORDER` (L1) |
| F15 | `installer/system` holds the nominal voltage, the host name, the extra host names and the time server | `api/src/route.rs`, `parse_system` |
| F15b | The extra host names are the list of the names that Nova accepts as Host **and** as Origin. The host name is on it too, but it is one label without a dot: no public site can have it | `guard.rs`, `HostPolicy`; `config/src/validate.rs:458` (L1) |
| F16 | The pages read each other: Load shedding, Solar and Measurements read `installer/limits` for the phases only; Load shedding, Solar and MQTT read the measurements; Measurements reads the shedding and solar settings. The update reads `installer/limits` first, to see that the session is alive, and refuses to start without a token, in two places | `web-ui/src/SheddingEditor.svelte:27`, `SolarEditor.svelte:38`, `Measurements.svelte:29`, `MqttEditor.svelte:35`; `lib/firmware.svelte.ts:51` and `:63`, `lib/api.ts:279` |
| F16b | The Charge screen reads the schedule without a token, for the goal. The save of the schedule sends none either | `web-ui/src/Charge.svelte:36`; `lib/schedule.svelte.ts`, `save` |
| F17 | The refresh delay is one value, written by the shedding and by the solar resource, 5 to 600 s | `config/src/manager.rs:386`, `validate.rs:68` |
| F18 | The information document is open, sent on the event stream, and sent again when it changes | `local-api`, "The event stream carries the unit information" |
| F19 | An image is taken for Nova by the project name in its own header. Nova checks no signature | `nvs-map/src/app_image.rs:27,110` |
| F20 | The installer path of C1: one slot, a new `$GS`, the command in the next frame, the outcome after a resync. Its resource `installer/controller` needs a session | its D2, D3, D8, D9; `rapi/src/link/installer.rs` |
| F21 | The UI is 116,681 B of 118,784. The release image is 1,245,440 B, 177,424 B under its gate, which already keeps 150,000 B for TLS | tasks of `m3-controller-health`, 2026-12-27; `flash-build-settings` |

## Goals / Non-Goals

**Goals:** one table that says which page a route belongs to, one place that decides, and a choice that fails closed. **Non-Goals:** roles, users, rights per setting.

## Decisions

### D1 One set of pages, and three pages that are not in it
`api` gets one type, a set of the pages **that can be opened**, one bit each: Schedule, Solar, Load shedding, Vehicle, Network, MQTT, Measurements, Energy counter, Firmware. Its numbers are part of the flash format and are never reused.

Access, Electrical installation and Safety have no bit. So nothing can say that they are open: not the API, not a damaged or forged record, not a mistake in a table.

Each protected row of the route table carries the set of pages that give access to it. The empty set means: always a session.

| Route | Pages |
|---|---|
| `schedule` PUT | Schedule. The GET stays open to all, as today |
| `installer/solar` PUT; GET | Solar; Solar, Measurements |
| `installer/shedding` PUT; GET | Load shedding; Load shedding, Measurements |
| `installer/vehicle` GET, PUT | Vehicle |
| `installer/system` GET, PUT; `ap-password`; `wifi-scan`; `wifi-join` | Network |
| `installer/host-names` GET, PUT | none (Access) |
| `installer/mqtt` GET, PUT | MQTT |
| `installer/measurements` PUT; GET | Measurements; Measurements, Load shedding, Solar, MQTT |
| `installer/energy`, `energy/import`, `energy/reset` | Energy counter |
| `installer/firmware` | Firmware (D7) |
| `installer/restart` | Network, Firmware: both have the button |
| `installer/limits`, `installer/voltage` | none (Electrical installation) |
| `installer/controller` (C1, C2) | none (Electrical installation, Safety) |
| `installer/controller/calibration` (C2) | Energy counter |
| `installer/controller/display`, `installer/controller/restart` (C2) | Firmware |
| `installer/access`, `auth/pin`, `auth/logout`, `installer/factory-reset`, `installer/console`, `installer/console/rapi` | none |

A write that stores a setting names one page at most. A read can name several, because an open page must be able to show what it needs (F16). None of these reads holds a secret (F11).

**Schedule.** Only the write is protected when the page is. The slots are on MQTT and the Charge screen shows the goal without a password (F16b), so a protected read would hide nothing.

`state`, `info`, `events` and the charge commands stay open, as today. The commands of the Charge screen are not a settings page.

Rejected: checks by page in the UI only (anyone could call the route); a table in the UI and one in Nova (they would drift).

### D2 One function decides
`authorize` takes the set of the route and the token, and gives the same witness as today (F1, F2):
1. The pages open now are:
   - unit without a password: Schedule only;
   - credentials unreadable or lost ("recovery required"): none, because the choice is lost with them;
   - otherwise: the stored choice, whatever the network (D3).
2. If one of them is in the set of the route, the request passes. The token is not looked at, and no session is prolonged.
3. Otherwise, the rules of today: 409 `pin_not_set`, 409 `recovery_required`, or a live session, else 401.

The choice lives in `InstallerAuth`, beside the state of the password, and changes only when the store is confirmed. The set travels with the closed body, so a handler cannot ask for the wrong page.

The length limit of `Authorization` moves into step 3. A proxy that adds its own long header still reaches an open page, as Schedule does today.

### D3 The charger's own Wi-Fi counts like the home network
An open page is open on both (owner). By F9 the access point starts by itself when the home Wi-Fi is lost, and its factory password is public. The user is responsible for changing it. So the Access page warns while that password is in force and a page other than Schedule is open or being opened (D10).

### D4 Other web sites stay out, with what exists
On a protected page, a page of another site fails because it has no token. On an open page, these stop it, and ask nothing of the user:

| Attack from the user's browser | Stopped by |
|---|---|
| A script or a form of another site writes | Origin, 403 (F4, F6). Without the right media type: 415 (F5) |
| The same from a sandboxed frame, `Origin: null` | 403 (F4) |
| A page on the same name and another port, behind the same proxy | the preflight gets 405 without a CORS header, so the request is never sent (F5, F6) |
| It reads a resource | the answer has no CORS header: the script gets nothing |
| DNS rebinding | Host, 403 (F4) |
| The page of Nova in an invisible frame | F8 |
| It sends a firmware file | Origin, then the media type, both checked before the body (F3, F5) |

Two independent checks stand before each write, and none is new. What is new is that they are now alone, so a test runs them on every route that can be open: a route added later without them fails that test. `Sec-Fetch-Site` is not used: by F7 it does not arrive over plain http.

No GET stores anything or sends a command that changes something. This becomes a tested rule (`GET installer/energy` does send one, `$GU`, which only reads).

**The names stay behind the password.** The Host check is what stops DNS rebinding. By F15b, whoever can add an extra host name can add the name of a web site, and that site can then use the open pages from the user's browser. So the extra host names have a route of their own that always needs a session (D9). They were on Access first; the owner looked for them on Network (2026-12-28), so they stand there, and an open Network page shows a login in their place.

**Behind a proxy.** A proxy that answers `OPTIONS` itself, with its own CORS headers, takes away the fourth row of the table: Nova accepts an allowed name on any port. The guide says that the proxy must not add them.

What remains is accepted: any device or program on the home network or on the charger's own Wi-Fi can use an open page. If a proxy makes Nova reachable from the Internet, so can anyone there. The UI and the guide say it.

### D5 The choice is an entry of the credentials record
One 16-bit number, `open_pages`. By F12 and F13 an entry costs one line, and a new record touches the storage format.

- Default: Schedule. Not stored while at its default, so a unit that is updated behaves as today.
- A bit without a page is ignored, never invalid: by F12 an invalid entry would put the unit in "recovery required".
- A page added later has a new bit, clear in every stored record: protected.
- Record unreadable: nothing is open (D2). Record erased by a factory reset: default.
- A change of the password keeps the choice.

The rule of the schema says that access is never an optional entry, because an older image could lose it without a word. Here the loss closes every page but Schedule. The one bad case is a user who protected Schedule, went back to an image without this change and changed the password there. The rule gets this exception, in the spec and in its test.

### D6 Changing the choice asks for the password again
`PUT /api/v1/installer/access` with `{"open_pages": ["schedule", "solar"], "current_pin": "..."}`: a session **and** the current password, as for a password change.

By F3 the firmware upload asks for the password again, so that a stolen token is not enough. If a token alone could open the Firmware page, that protection would be gone.

- It uses the one slot of the password change: same lockout, same 429 while another check runs, same store.
- An unknown name, or one of the three pages, is 422 `invalid_field` and nothing is stored.
- 200 only once it is stored. The sessions stay.
- `info` carries `open_pages` (F18): the pages that are open now. That is the stored choice, Schedule alone on a unit without a password, and an empty list with lost credentials. It tells an intruder nothing that one request would not, and it saves a GET and a revision counter.

A request that passed before a page was closed goes on: one installer command within 10 s, or an upload that already runs.

### D7 The Firmware page, open
| Action | On an open page |
|---|---|
| Versions, restart Nova; with C2, restart the controller and the display type | no password |
| Install a firmware, of Nova or not | no password. `Nova-Installer-Pin` is not read |
| Factory reset | session, current password and typed confirmation, always |
| Change the password or the choice | on Access, always protected |

Any firmware is accepted (owner). A firmware that is not Nova still needs `confirm=foreign-image`, and no vehicle. The checks of the image and the confirmations stay as they are. They protect from a mistake, not from an attack: by F19 an image can call itself Nova.

So whoever reaches an open Firmware page can change everything, the three protected pages included, read every stored password, and stay after the page is closed. This is accepted, and the warning says it (D10).

The factory reset is never open: it erases the password and the choice.

### D8 A grant is made for a command, not for a page
Installer commands need an `InstallerGrant`, made today from a live session. On an open page there is none.

`InstallerAuth::grant` takes the command, and gives it back with its grant in the one type that the slot of C1 takes (its D9): a handler cannot put another command beside the grant. One `match` in `auth.rs`, without a default arm, gives the pages of each command, then `authorize` of D2 decides.

**This change brings the function, and every command that exists then has no page**: the cable detection of C1 always needs a session. C2 brings the first commands of pages that can be open: the restart and the display type (Firmware), the calibration (Energy counter).

So an open page can only give a grant for its own commands, even if a handler is wrong. A new command does not compile until its page is chosen. The rest does not change: `auth.rs` is the only place that can create a grant, it lives 10 s, it is used once, and normal code has no such command. The safety note of `InstallerGrant::new` becomes "a live session, or a page that the installer opened".

### D9 A resource never spans a protected and an open page
**Nominal voltage.** By F15 it sits with the host names, and now belongs to Electrical installation. It moves to `GET` and `PUT /installer/voltage`, `{"nominal_voltage_mv": 230000}`; `installer/system` no longer has it. Both write the same record from its stored value, as the Wi-Fi join does. `system_rev` counts a change of either.

**Extra host names.** For the reason in D4, they move to `GET` and `PUT /installer/host-names`, `{"extra_host_names": [...]}`, with the same rules, in the same record, and `system_rev` counts them too. `installer/system` refuses the field.

**Controller settings.** `installer/controller` stays always protected. A setting that is shown on a page that can be opened gets a resource of its own, with the same body and the same code behind it: `installer/controller/calibration` (Energy counter) and `installer/controller/display` (Firmware). The GET of `installer/controller` does not hold them. C2 builds them; the fault counters stay with Safety.

**Phases.** Three pages read `installer/limits` for the phase count only (F16). `info` gets `phases`, null until the installer chose them, so that the electrical settings need no exception.

**Refresh delay.** One value on two pages (F17). Whoever can save one of the two can change it, within 5 to 600 s. Asking for the password of the other page would lock an open Solar page because Load shedding is protected; the owner refused such links between pages.

Rejected: decide from the body of the PUT. The body would be read before the access check, and the GET would still need a filter.

### D10 The pages
| Address | Title | Holds |
|---|---|---|
| `#schedule`, `#solar`, `#shedding`, `#vehicle`, `#mqtt`, `#measurements` | as today | as today |
| `#network` | Network | Wi-Fi, access point password, host name, time server, extra host names (always with the password), restart Nova |
| `#electrical` | Electrical installation | installer maximum, phases, voltage, restart Nova; with C1 and C2, the cable detection, the two maximums of the controller and the service level |
| `#safety` | Safety | with C2: the eight checks and the fault counters |
| `#energy` | Energy counter | total, import, reset; with C2, the calibration |
| `#firmware` | Firmware | versions of Nova and of the controller, update, restart Nova, factory reset; with C2, the restart of the controller and the display type |
| `#access` | Access | installer password, protected pages |

- Safety is listed by the change that brings its first setting. An empty page helps nobody; the health of the charger stays on Charger status.
- Old addresses: `#wifi` leads to `#network`, `#update` to `#firmware`, `#installer` to the list.
- One table in the UI gives each page its group, its icon and whether it can be opened. A page asks for the password if it is not open and there is no session. A padlock marks these pages in the list. The login form is the one of today, on the page itself.
- An unexpected 401 on an open page shows the login, as today: the choice changed meanwhile.
- **Access** shows one switch per page, grouped by subject under the sentence on the ticks (the first UI repeated "Ask for the password" on every line: too heavy to read), and names the three others in one line, without a switch. One password field and one button save them all.
- **Warnings.** One sentence stands above the switches, always. Some pages add their own as soon as their switch is off, before the save. The guide explains the rest.
- The links inside the UI go to the new pages: the warning on the access point password to `#network`, the locked console to `#access`, the missing phase count of Load shedding to `#electrical`.
- **Factory reset** without a session has one password field: the page logs in with it, then sends the reset.
- The setup keeps its steps and its session.

| Where | English | French |
|---|---|---|
| Above the switches | Without the password, anyone on your home network or on the charger's own Wi-Fi can change the page. From the Internet too, if you opened access to it. | Sans mot de passe, toute personne sur votre réseau ou sur le Wi-Fi de la borne peut modifier la page. Depuis Internet aussi, si vous y avez ouvert l'accès. |
| The same place, while `ap_password_default` is there and a page other than Schedule is open or being opened | The charger's own Wi-Fi still has its factory password, which anyone can find. It starts by itself if your home Wi-Fi is lost. Change it on the Network page. | Le Wi-Fi de la borne a encore son mot de passe d'usine, que tout le monde peut trouver. Il démarre tout seul si votre Wi-Fi est coupé. Changez-le dans Réseau. |
| Load shedding, Solar, Measurements, MQTT | Wrong values can stop load shedding from protecting your main breaker. | De mauvaises valeurs peuvent empêcher le délestage de protéger votre disjoncteur général. |
| Network | The charger can then be connected to another network, which can receive the MQTT password. | La borne peut alors être connectée à un autre réseau, qui peut recevoir le mot de passe MQTT. |
| Firmware | Any firmware can then be installed. It could change everything, electrical limits and safety checks included, read your Wi-Fi and MQTT passwords, and stay even if you protect the page again. | N'importe quel firmware peut alors être installé. Il pourrait tout modifier, limites électriques et contrôles de sécurité compris, lire vos mots de passe Wi-Fi et MQTT, et rester même si vous protégez à nouveau la page. |
| Protected pages, one line | Access, Electrical installation and Safety always ask for the password. | Accès, Installation électrique et Sécurité demandent toujours le mot de passe. |
| Above the switches | The ticked pages ask for the installer password. | Les pages cochées demandent le mot de passe installateur. |
| MQTT page, address edited (D11) | New address: type the MQTT password again, or clear it. | Nouvelle adresse : saisissez à nouveau le mot de passe MQTT, ou effacez-le. |

Until C2 lists Safety, the line of the protected pages leaves it out.

### D11 A stored password never follows a new address
By F11, whoever can write the MQTT settings can name a broker of their own, leave the password out, and receive the stored one. Today that takes a session, which already allows worse. On an open MQTT page anyone on the network could do it, and the password of the home's broker is worth more than the charger.

So a PUT that changes `host` or `port` while a password is stored must carry `password`: the password itself, or an empty text to clear it. Otherwise: 422 `invalid_field` naming `password`, and nothing is stored. The rule holds for everybody, session or not: it is one rule less to explain, and the Wi-Fi join already works this way (F11b).

- It is judged where the settings are stored, on the record in force, after the 503 and 409 checks, like the rule on a password without a user.
- Host and port are compared as they are written. A change of case only asks for the password once more.
- The page says it beside the password field as soon as the address is edited.

**What is left.** On another network the same address can be another machine. Whoever reaches an open Network page can connect the charger there, and Nova sends the password to that machine. Nova cannot tell. It is accepted and said in the sentence of Network.

### D12 The size limit
126,976 B (+8,192), for this change and the UI of the two others. By F21 the release image keeps at least 167,129 B under its gate if the UI takes everything up to the new limit. The Rust code of the three changes is on top and measured by each. Places: `ui_pack.rs`, `build.sh`, `Cargo.toml` and `README.md` of `firmware/esp32`, `AGENTS.md`, `crates/api/tests/ui_budget.rs`, `web-ui/scripts/size.mjs`, and two specs.

## Failure modes

Invariants, each with a test:
- I1: Access, Electrical installation and Safety never pass without a live session, whatever is stored or sent.
- I2: on a unit without a password, no page but Schedule passes without a session; with lost credentials, none. The network of the request changes nothing.
- I3: a route that can be open refuses a foreign Host, a foreign or `null` Origin and a wrong media type before anything else happens (a short JSON body may already be in the buffer, but nothing interprets it); the names that it accepts change only with a session.
- I4: a grant is made only for a command of a page that is open or behind a live session.
- I5: the stored broker password goes only to the host and port for which it was typed. Nova cannot tell another machine that has this address on another network.

| Step | Failure | Result |
|---|---|---|
| Choice stored | write fails | 503 `storage_error`, the old choice stays in force and in flash |
| | power cut | old or new record, never a mix; a cut before the answer: the page reads `info` again |
| | client gone | the store ends by itself; `info` tells |
| | password change at the same time | one slot: 429. Neither can overwrite the other |
| | factory reset or restart at the same time | refused as the password change is; the reset erases the record last |
| | stolen token | 401 `wrong_pin`, counted by the lockout |
| Choice read | record unreadable or lost | recovery required, nothing open |
| | bits of unknown pages | ignored; the three pages cannot be among them |
| | older image, after an update that failed | it ignores the entry, and asks for the password as before |
| Factory reset cut short | credentials still there | password and choice as before; the electrical settings are already erased, so no charge |
| Page closed while another browser uses it | next request | 401, login shown |
| Request on an open page with an old token | | passes; the token is not looked at |
| Too many wrong passwords | lockout | open pages go on; the protected ones wait |
| Upload on an open page | page closed during it | it ends: it was allowed when it began |
| | image cut, refused, or that does not start | as today: checks, read back, return to the previous version |
| | a vehicle charges | 409 `charge_in_progress`, as today |
| | foreign image without the confirmation | 409 `confirmation_required`, nothing erased |
| | foreign image with a vehicle plugged in | 409 `vehicle_connected`, nothing switched, as today |
| MQTT address changed | without the password | 422, the old settings stay in force |
| | host changed, then set back | each PUT is judged on the record in force: no way around in two steps |
| | write fails, or power cut | the old or the new record, whole; the password is in the same record |
| Voltage, host names, Wi-Fi join and system settings | two writes one after the other | each starts from the stored record, so neither undoes the other |
| | system record unreadable, then a host name or a Wi-Fi join stored from an open page | the default voltage is stored with a mark, so the warning stays, after a restart too, until the voltage itself is stored. Extra names that were lost with the record are not announced: Nova answers to fewer names, never more |
| | extra names dropped, then another setting stored | their own mark: the warning stays until the names are stored |
| | older image, after an update that failed, writes this record | the marks go, the default voltage stays |

## Risks / Trade-offs

What an open page gives to anyone who reaches it, on the home network, on the charger's own Wi-Fi, or from the Internet if the user opened that way:

| Page | Worst use | Answer |
|---|---|---|
| Schedule, Vehicle | charge at another time, wrong battery level | accepted; Schedule is so today |
| Solar, Load shedding, Measurements, MQTT | load shedding off or fed with false values: the main breaker trips. With MQTT, a false server that sends charge commands | accepted (owner), said in the warning. The installer maximum and the controller still hold. The stored broker password does not leave (D11) |
| Network | the charger leaves the home Wi-Fi, or gets another access point password. On another network, the machine that has the broker's address receives the MQTT password | accepted, said in the warning; the access point and the installer password remain. The names of allowed sites are not on this page (D4) |
| Energy counter | total set to 0; later, a false calibration, which also misleads load shedding and the over-current check | accepted (owner); C2 brings the calibration, and with it the sentence of this page |
| Firmware | restarts again and again; uploads that never end (300 s each): no charge meanwhile, and load shedding on its fallback; any firmware, with what D7 says | accepted (owner), said in the warning; the restarts of the controller are spaced by 60 s (C2) |
| All | passwords read back | impossible through the API (F11, F11b); a firmware installed on an open Firmware page can read them all |

- [Plain http: a password typed on a hostile network can be read] → as today, until TLS.
- [Three changes modify "Installer controller commands need an installer grant"] → fixed order, C1, then this change, then C2, to build the API and to archive. Each text starts from the one before (done 2026-12-27).
