Base: the branch of `m3-cable-current-detection` (C1) and `m3-controller-installer-tools` (C2).

Order on that branch: group 2 of C1 first, because both work in `rapi` and in `installer_auth.rs`. Then groups 1 to 5 here, before the UI tasks of C1 and C2 (C1 4.1, C2 3.2 and 3.3). Group 6 needs the installer slot of C1 (its 3.2) and can come after group 5; nothing else here waits for it. This change can ship without a row of C1 or C2.

## 0. Gate

- [ ] 0.1 The owner answers Q1 and Q2 of the design. Check: the answers are written in the design; if Q1 is (b), D7, `firmware-update`, `web-ui` and tasks 3.1 and 5.4 are corrected first
- [ ] 0.2 Probe, with the owner, test charger without a vehicle: `$FR` from the debug console, three times, as the charger is today (one check off). Check: the time from `$FR` to `$AB` is noted as F29. With 1.5 s more for each of the five other checks (F21), it stays under 15 s; if not, the 20 s of D11 are raised [L3]
- [ ] 0.3 Fresh design review by an `architect` who did not write this. Check: no open high or medium finding
- [ ] 0.4 `safety-reviewer` on the design, after 0.3: D2 to D8 and D11 in particular. Check: no open high or medium finding

## 1. Storage of the choice

- [ ] 1.1 `config`: the set of pages with its fixed bits, the entry `open_pages` of the credentials record (D5), the exception in the rules and in the test `safety_records_have_only_the_allowed_entries`. Check: the golden records are unchanged; tests of an absent entry, every bit set, a record cut at every byte, a password change that keeps the choice, a factory reset [L1]
- [ ] 1.2 `nova-nvs`: `inspect` tells that the credentials record decodes with the entry; `provision` takes the open pages for the L2 fixtures. Check: `cargo test -p nova-nvs` [L1]

## 2. Access in `api`

- [ ] 2.1 The set of pages on each row of the route table, carried with the closed body; `authorize` as in D2, with the interface; every caller of F1. Check: one table test that gives the pages of every route and fails for a row that it does not name; for each open page alone, every route of the table answers as expected, with and without a session, on both interfaces, on a unit without a password and with lost credentials (I1, I2); a write with two pages fails a test [L1]
- [ ] 2.2 I3 on every route that can be open: foreign Host, foreign and `null` Origin, another port with `OPTIONS`, wrong and missing media type, before the body is read; no GET leads to a store or a command. Check: the test takes its routes from the table of 2.1, so a new one is covered by itself [L1]
- [ ] 2.3 `grant` by command (D8), and the safety note of `InstallerGrant::new`. Check: with nine pages open and no session, only a command of an open page gets a grant (I4); `cargo test -p rapi --test unsafe_policy`; the tests of C1 pass with the new signature [L1]
- [ ] 2.4 `PUT installer/access` in the slot of the password change (D6). Check: tests of a wrong password, the lockout, both changes at once in both orders, a failed store, a client that leaves, an unknown name and the three pages; no session ends [L1]
- [ ] 2.5 `installer/voltage`, `installer/system` without it, `system_rev` for both (D9); `open_pages` and `phases` in `info`. Check: contract tests, `api/openapi.yaml`, `api/check.sh`; a voltage and a host name stored one after the other, in both orders, are both kept [L1]
- [ ] 2.6 Review of groups 1 and 2 by a read-only `senior-dev` and the `safety-reviewer`. Check: no open finding

## 3. Firmware

- [ ] 3.1 `firmware_update::admit`: no session and no password on an open page, both for `confirm=foreign-image` (D7). The proof that lets an upload start can come only from a password check or from an open page. Check: tests of the four cases on both interfaces; the order of the refusals is unchanged on a protected page [L1]
- [ ] 3.2 The glue: interface passed to every access check, the new routes, `info`. Check: `firmware/esp32/build.sh release esp32` and `test esp32s3`, clippy; image size, HTTP task size and main stack recorded [L1]
- [ ] 3.3 L2: `test_api_routes.py` with the pages; one page opened, used without a token, closed, and a restart in between; the access point still asks; an update on an open page; foreign image and factory reset still ask. The tests that send the voltage through `installer/system` are corrected. Check: pass in the emulated chain [L2]
- [ ] 3.4 Review of the diff by a read-only `rust-dev`, and the `safety-reviewer` for 3.1. Check: no open finding

## 4. Size limit

- [ ] 4.1 126,976 B in `firmware/esp32/ui_pack.rs`, `build.sh`, `Cargo.toml`, `README.md`, in `AGENTS.md`, `crates/api/tests/ui_budget.rs` and `web-ui/scripts/size.mjs`. Check: `git grep` for 118,784, 118784 and 118_784 finds only the two specs, archives and dated results; `cargo test -p api --test ui_budget`; `check-guard.sh` still refuses an oversized image [L1]

## 5. Web UI

- [ ] 5.1 The table of pages, the grouped list with the padlocks, the new addresses and the old ones, the login by page (D10). Check: `npm run check`, `npm test`; a test per old address; keyboard and screen reader checks of the list [L1]
- [ ] 5.2 The content of the old Installer page on its new pages: Network, Electrical installation, Energy counter. The setup is unchanged. Load shedding, Solar and Measurements take the phases from `info`. Check: `npm test`; no request gets 401 when a page is open alone, for each of the nine [L1]
- [ ] 5.3 Access: password, switches, the line of the protected pages, the warnings, one password for the save. Check: a test per warning in both languages; an unsaved choice survives a wrong password; a page closed from elsewhere shows its login [L1]
- [ ] 5.4 Firmware: versions, update, restart of Nova, factory reset, with the single password field without a session. Check: tests of a Nova image, another firmware and a reset, on an open and on a protected page [L1]
- [ ] 5.5 Playwright: the list in both languages at 360x640 and 1280x720, one page opened and closed, the old addresses, the update; the present files corrected. Check: `npm run test:e2e -- --project=chromium` [L1]
- [ ] 5.6 The help texts that name "Installer" (`shedding`, `grid_voltage`, both languages). The guides in both languages: the installation guide by page, the table of the settings, each path "Settings > Installer" or "Settings > Wi-Fi"; what an open page allows, that a proxy open to the Internet opens it to anyone, that Nova's own Wi-Fi network always asks, that a lost password is still lost. New pictures of Settings. Check: `node scripts/help.mjs`; no "Installer" or "Installateur" page left in `docs/`; "firmware" and never "micrologiciel"; read by the owner
- [ ] 5.7 Code review of group 5. Check: no open finding; `tools/ui-size.sh origin/main` reported here, and what is left of the limit for C1 and C2

## 6. Restart of the controller

- [ ] 6.1 `nova-rapi-relay`: `$FR` from a failed start and with a slow start of 14 s, a stuck relay with the check on and off, a lost `$FR`. Check: relay tests [L1]
- [ ] 6.2 `rapi`: `RestartController`, the table of D11, the wait for `$AB`. Tests first. Check: one test per line of the table, with the vehicle flag clear and set; each of these versions fails a test: one that decides on an older reading (I5), one that ignores the relay flag, one that trusts state 0xFE after a start that reported 0x08, one that ends the wait when the link goes down, one that sends twice; the console's `$FR` is unchanged; the command joins `link_invariants` at default size [L1]
- [ ] 6.3 `evse-core`: a restart in Off, in a pause, in Normal with a vehicle, longer than the time to a link down. Check: no stop at the charger is recorded, no pause of the user ends, the first command after `$AB` is `$FS` or Nova's current [L1]
- [ ] 6.4 `api` and firmware: the route, its codes, the slot, the 23 s. Check: contract tests, one per refusal; no connection bound of the server cuts the wait; `api/openapi.yaml` [L1]
- [ ] 6.5 The button, its confirmation and its messages on Firmware. Check: a test per refusal; `tools/ui-size.sh origin/main` reported [L1]
- [ ] 6.6 Scenarios: from 0x01, from a failed self-test, refused during a charge, refused with a stuck relay and the check off, without a token on an open and on a protected Firmware page. Check: pass in the emulated chain [L2]
- [ ] 6.7 Review of group 6 by a read-only `senior-dev` and the `safety-reviewer`. Check: no open finding

## 7. End

- [ ] 7.1 `safety-reviewer` on the whole diff. Check: no open finding
- [ ] 7.2 `tools/check.sh` on the merged tree. Check: every job passes [L1, L2]
- [ ] 7.3 Texts of C1 and C2 in line with this change: the pages of their rows, `installer/controller/calibration` and `installer/controller/display` (D9), the button in C2 D5, and "Installer controller commands need an installer grant", which all three modify. Check: `openspec validate --strict` on the three changes

## 8. Hardware

- [ ] 8.1 Test charger, with the owner: Settings on a phone and on a computer; Solar opened, used without the password, closed again; the update from an open Firmware page, then protected again. Check: each step does what its page says [L3]
- [ ] 8.2 Test charger, no vehicle: "Restart the controller" in Normal and in Off. Check: the page says that it restarted, the time is noted, the mode and the limits are as before [L3]

## Workflow follow-up

- `README.md`: the line of the roadmap and the size of the UI, in the commit that archives this change.
