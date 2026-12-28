Base: the branch of `m3-cable-current-detection` (C1) and `m3-controller-installer-tools` (C2). The table at the top of the `tasks.md` of C1 gives the steps of the three changes.

- Built after group 2 of C1, because both work in `installer_auth.rs`, and before the API and UI tasks of C1 and C2 (C1 3.1 and 4.1, C2 3.1 to 3.3), which use the pages and the grant of this one.
- This change can go to `main` without a setting of C1 or C2.
- Archived after C1 and before C2: "Installer controller commands need an installer grant" is modified by the three, each from the text of the one before.

## 0. Gate

- [x] 0.1 The owner's answers (2026-12-27): an open Firmware page accepts any firmware without the password (D7); the charger's own Wi-Fi counts like the home network (D3)
- 0.2 (probe of the restart) and group 6 (restart of the controller) are now in C2: its 0.3, 1.4, 2.7, 2.8, 3.5 and 3.6
- [x] 0.3 Fresh design review by an `architect` who did not write this: done 2026-12-27, findings applied. Check: no open high or medium finding
- [x] 0.4 `safety-reviewer` on the design: done 2026-12-27, findings applied. Check: no open high or medium finding

## 1. Storage of the choice

- [x] 1.1 `config`: the set of pages with its fixed bits, the entry `open_pages` of the credentials record (D5), the exception in the rules and in the test `safety_records_have_only_the_allowed_entries`. Check: the golden records are unchanged; tests of an absent entry, every bit set, a record cut at every byte, a password change that keeps the choice, a factory reset [L1]
- [x] 1.2 `nova-nvs`: `inspect` tells that the credentials record decodes with the entry; `provision` takes the open pages for the L2 fixtures. Check: `cargo test -p nova-nvs` [L1]

## 2. Access in `api`

- [x] 2.1 The set of pages on each row of the route table, carried with the closed body; `authorize` as in D2; every caller of F1. Check: one table test that gives the pages of every route and fails for a row that it does not name; for each open page alone, every route of the table answers as expected, with and without a session, on a unit without a password and with lost credentials (I1, I2); a write that stores a setting and names two pages fails a test; `GET schedule` answers without a session in every case [L1]
- [x] 2.2 I3 on every route that can be open: foreign Host, foreign and `null` Origin, another port with `OPTIONS`, wrong and missing media type, before the body is interpreted; no GET leads to a store, or to a command that changes something (`$GU` of `GET installer/energy` is allowed); a name added without a session is never accepted as Host. Check: the test takes its routes from the table of 2.1, so a new one is covered by itself [L1]
- [x] 2.3 `grant` by command (D8), which gives the command and its grant together, and the safety note of `InstallerGrant::new`. Check: with nine pages open and no session, no command that exists gets a grant (I4); `cargo test -p rapi --test unsafe_policy`; the tests of C1 pass with the new signature [L1]
- [x] 2.4 `PUT installer/access` in the slot of the password change (D6). Check: tests of a wrong password, the lockout, both changes at once in both orders, a failed store, a client that leaves, an unknown name and the three pages; no session ends [L1]
- [x] 2.5 `installer/voltage` and `installer/host-names`, `installer/system` without these two, `system_rev` for the three (D9); `open_pages` and `phases` in `info`, `open_pages` also without a password and with lost credentials. Check: contract tests, `api/openapi.yaml`, `api/check.sh`; a voltage, the extra names and a host name stored one after the other, in every order, are all kept [L1]
- [x] 2.6 The broker password (D11, I5), in `stage_mqtt`. Check: another host, another port and both, with and without `password`, with a session and on an open page; two PUTs in a row; nothing stored after a refusal, and no connection opened [L1]
- [x] 2.7 Review of groups 1 and 2 by a read-only `senior-dev` and the `safety-reviewer`. Check: no open finding

## 3. Firmware

- [x] 3.1 `firmware_update::admit`: no session and no password on an open page, with `confirm=foreign-image` too (D7). The proof that lets an upload start can come only from a password check or from an open page. Check: tests of a Nova and of a foreign image, on an open and on a protected page; without a password: 409 `pin_not_set`; with lost credentials: 409 `recovery_required`; a foreign image without the confirmation or with a vehicle still refused; the order of the refusals is unchanged on a protected page [L1]
- [x] 3.2 The glue: the new routes, `info`. From review 2.7:
  - `installer_path::answer` checks the `Access` that came in `Call::Installer`; every other handler uses `InstallerAuth::open`, `schedule_path::put` included; the console gate of `hooks.rs` uses `Access::SESSION`. No `Access` or `Authorized` is kept beyond its request.
  - `SetAccess` ends through `drive_pin_write`, like the password change: a ticket that is dropped blocks every password check until a restart.
  - `UploadCheck::Open` skips the hash loop only: `Held::matched` still judges a fresh view, without an `.await` in between.
  - `info`: `open_pages` from `InstallerAuth::open_pages()`, empty while that state is not there, never from the stored record; the two locks are not nested; a change of the pages or of the phases sends a new `info`.
  - The system settings serve three routes: one write at a time, and its result is reset before the next one is staged.

  Check: `firmware/esp32/build.sh release esp32` and `test esp32s3`, clippy; image size, HTTP task size and main stack recorded [L1]

  Recorded 2026-12-27 against bf403591 (same toolchain): `release esp32` 1,250,368 → 1,258,352 B (headroom 164,512), `test esp32s3` 1,320,432 → 1,327,824 B; main stack 35,792 → 35,744 B (esp32), 90,920 → 90,872 B (esp32s3); HTTP pools unchanged, 27,328 B (station) and 11,712 B (access point); stack frame of `Api::answer` 2,944 → 3,200 B. The high-water mark of the stack is left to 3.3.
- [x] 3.3 L2: `test_api_routes.py` with the pages: every route of the table without a token, with the nine pages open (each route behind a session answers 401), then with each page open alone; no CORS header in any response; a second change of the pages right after the first is accepted; one page opened, used without a token, closed, and a restart in between; the same page used through the access point; an MQTT page opened, another broker without the password refused; the factory reset still asks. From review 3.4:
  - a protected Schedule: PUT 401 without a token, stored with one, GET open;
  - a login right after a wrong password on `installer/access` is not held at 429;
  - `open_pages` and `phases` reach a stream client within 5 s, and are right after a restart;
  - the three system routes one after the other, and two at once (one 200, one 503), nothing lost;
  - on an open Firmware page: a Nova image; a foreign image without the confirmation, with a vehicle, and accepted; 409 while a charge runs; the hold released when the client leaves; the page closed during the upload;
  - a foreign Host and Origin refused through the access point too;
  - with `force-hook-gate` and nine pages open, `/debug/` answers 401;
  - an unreadable system record: the warning survives a host name write and a restart.

  The tests that send the voltage or the extra names through `installer/system`, or change the broker without its password, are corrected. Check: pass in the emulated chain [L2]
  Recorded 2026-12-27 (L2, test image esp32s3): `test_api_routes.py` 18 passed (75 s), `test_ota_open_page.py` 5 passed (211 s), the other changed files passed. Main stack at most 18,172 of 90,712 B, lowest free heap 51,512 B (access point). `test_schedule.py` 7 passed (31 min 38 s) on an image built with `NOVA_SNTP_PORT=12123`.
- [x] 3.4 Review of the diff by a read-only `rust-dev`, and the `safety-reviewer` for 3.1. Check: no open finding

## 4. Size limit

- [x] 4.1 126,976 B in `firmware/esp32/ui_pack.rs`, `build.sh`, `Cargo.toml`, `README.md`, in `AGENTS.md`, `crates/api/tests/ui_budget.rs` and `web-ui/scripts/size.mjs`. Check: `git grep` for 118,784, 118784 and 118_784 finds only the two specs, archives and dated results; `cargo test -p api --test ui_budget`; `check-guard.sh` still refuses an oversized image [L1]

## 5. Web UI

- [x] 5.1 The table of pages, the grouped list with the padlocks, the new addresses and the old ones, the login by page (D10). Check: `npm run check`, `npm test`; a test per old address; keyboard and screen reader checks of the list [L1]
- [x] 5.2 The content of the old Installer page on its new pages: Network, Electrical installation, Energy counter, with the restart of Nova where the settings need it. The setup is unchanged. The save of the schedule sends the token (`lib/schedule.svelte.ts`). The links: warning on the access point password to `#network` (`ChargeWarnings`), locked console to `#access`, missing phase count in `SheddingEditor` to `#electrical`. The text of `system_config_unreadable` names the voltage and links to `#electrical`: it now stays until the voltage is stored. The sentence on the broker password (D11). Load shedding, Solar and Measurements take the phases from `info`. Check: `npm test`; no request gets 401 when a page is open alone, for each of the nine; a protected Schedule is saved with a session; a test per link [L1]
- [x] 5.3 Access: password, switches, the line of the protected pages, the sentences of D10, the warning on the factory password of the access point included, one password for the save. The extra host names, first here, are on Network since 2026-12-28, with a login of their own while it is open. Check: a test per sentence in both languages, and one that shows the access point warning only when D3 asks for it; an unsaved choice survives a wrong password; a page closed from elsewhere shows its login [L1]
- [x] 5.4 Firmware: versions, update, restart of Nova, factory reset, with the single password field without a session. On an open page (`info.open_pages`) the update neither reads `installer/limits` first (`lib/firmware.svelte.ts:63`) nor needs a token (`lib/firmware.svelte.ts:51`, `lib/api.ts:279`), and sends neither header. Check: tests of a Nova image, another firmware and a reset, on an open and on a protected page, without a token in this browser [L1]
- [x] 5.5 Playwright: the list in both languages at 360x640 and 1280x720, one page opened and closed, the old addresses, the update; the present files corrected. Check: `npm run test:e2e -- --project=chromium` [L1]
- [x] 5.6 The help texts that name "Installer" (`shedding`, `grid_voltage`, both languages). The guides in both languages: the installation guide by page, the table of the settings, each path "Settings > Installer" or "Settings > Wi-Fi"; what an open page allows, that a proxy open to the Internet opens it to anyone, that a proxy must not add CORS headers or answer `OPTIONS` itself (`https-access`), where the extra host names are now, that the charger's own Wi-Fi counts too and why to change its password, what any firmware can do on an open Firmware page, what another network can receive, that a lost password is still lost. New pictures of Settings. Check: `node scripts/help.mjs`; no "Installer" or "Installateur" page left in `docs/`; "firmware" and never "micrologiciel"; read by the owner. Done: accepted by the owner on 2026-12-28
- [x] 5.7 Code review of group 5. Check: no open finding; `tools/ui-size.sh origin/main` reported here, and what is left of the limit for C1 and C2. Done 2026-12-27, findings applied: 119,707 B (+2,905 B), 7,269 B left

## 7. End

- [x] 7.1 (2026-12-27, the three changes together: one medium and one low finding in the texts for a stuck relay, fixed; one test gap, closed by C2 3.4) `safety-reviewer` on the whole diff. Check: no open finding
- [x] 7.2 (2026-12-27, every area passed) `tools/check.sh` on the merged tree. Check: every job passes [L1, L2]
- [x] 7.3 Texts of C1 and C2 in line with this change: the pages of their rows, `installer/controller/calibration` and `installer/controller/display` (D9), the button in C2, and the `api-auth` requirement that the three modify. Done 2026-12-27, before C2 3.1 builds the resource. Check: `openspec validate --strict` on the three changes

## 8. Hardware

- [x] 8.1 Test charger, with the owner: Settings on a phone and on a computer; Solar opened, used without the password, closed again; the update from an open Firmware page, then protected again. Check: each step does what its page says [L3]. Done 2026-12-28 with a browser on the real charger, 390x844 and 1280x900, in French: every page opens, no sideways scroll, no console error; Solar opened, a value saved without the password, closed again; update 870a4ae to adf2d85 from an open Firmware page without a password in 57 s, then protected again; Network opened: the extra host names ask for the password alone

## Workflow follow-up

- `README.md`: the line of the roadmap and the size of the UI, in the commit that archives this change.
