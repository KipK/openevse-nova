# Tasks

Levels: [L1] host and local browsers, [L3] hardware (owner only; agents never tick them). No L2 task: only the version text of the firmware changes, and the L2 suite already serves the UI. Tests are named after their scenario.

**Go-ahead of the owner, 2026-12-23: coding starts once `m2-measurements-page` is committed (`ca316044`), without waiting for its archive.**

## 0. Review gate (before any code)

The probes are done (design F1 to F4, F8, F15).

- [x] 0.1 Design review by a fresh `architect`: D2, D4, D7 (policy unchanged), the texts of D8. 2026-12-23: two findings of high and medium weight (size measured with the wrong compressor, a release that silently reads `main`), folded with the low ones and the two owner decisions (short lines, W or VA)
- [x] 0.2 Rebase on `m2-measurements-page`: the six requirements modified here, text keys of D8, topic names, size of the UI before the change. Done 2026-12-23 on its committed state. **Left:** compare the six requirements once more when it is archived, then validate. Verify: `openspec validate m2-online-help --strict` with no "Archive would refuse" note; F15 updated. 2026-12-23: `m2-measurements-page` archived, the eight modified requirements compared one by one with the merged spec, only intended differences

## 1. Texts and check

- [x] 1.1 `web-ui-dev`: topic list, parser and limits in one module without runtime import; `scripts/help.mjs` (D9) in `npm run check`; `engines` raised to Node 22.18. Verify: the script runs on Node 22 in the CI job `ui` [L1]
- [x] 1.2 Parser tests: the format of D1; "Code in a help text"; "Guide link to another place" (`https:`, `javascript:`, `//`, `..`, an encoded `..`); HTML, empty text, title alone, CR; an accented section accepted ("Translated guide"); a property test on random text: no exception other than the refusal, and the link always starts with the `docs/` address (INV2) [L1]
- [x] 1.3 Check tests on small broken folders: "French text missing", "Guide section renamed", "Format that the window cannot show", a file without a topic, "Translated guide"; every link already in the two guides resolves (INV4) [L1]
- [x] 1.4 `docs.yml` on `docs/**` (checkout, Node 22, the script, nothing installed), an area `help` in `tools/check.sh` that runs only the script. Verify: `tools/check.sh --list` names `help` and not `ui` for a change of `docs/` only; the workflow turns red on a branch with one French file removed, then green [L1]. 2026-12-23: red on a branch without `fr/fallback.md`, green on `main`
- [x] 1.5 The 13 topics, English and French together, 1,500 characters at most, for non-technicians, with an example each. "firmware", never "micrologiciel"; no advice to add a margin to a limit. Labels as the UI writes them. `grid_power`, `grid_power_limit` and `power_limit` explain 1 VA = 1 W. Every statement that left a page (D8) is in its topic. Verify: `node web-ui/scripts/help.mjs`
- [x] 1.6 `esp-firmware-dev`: `build.rs` and `build.sh` of D4. Verify, in a scratch clone: "Tag added after a build" with an annotated and with a lightweight tag, loose and packed; "Release without its tag", with another tag on the commit; a dirty tree prints `help: main`; without a tag the version is the one of today; `release esp32` builds, `test esp32s3` with `--version-suffix` too (INV6) [L1]

## 2. Web UI (`web-ui-dev`)

- [x] 2.1 The fake API knows the host of a request and applies "one at a time" to Nova only. Verify: a test that sends two requests to Nova at once still fails [L1]
- [x] 2.2 Reading and window (D4, D5, D8). Verify: "Help of a setting", "Window closed early", "No Internet", "No answer", "Login page instead of the help", "Endless answer", "Published version", "Development build", "Tag not published", "Translation not written yet", "Slow help text"; "Installer session open" (no `Authorization`); no `info` yet gives `main`; INV3 after each failure [L1]
- [x] 2.3 Buttons on the three pages, short lines and labels of D8, unused keys removed, the heading fault of F19 fixed. Verify: "Unsaved edit kept", "Measurements without help", "Received limit without help", "Load shedding without help", "Save without help", "Meter in VA" (INV5, both languages, one and three phases); each line at most 90 characters; the buttons of the three pages are exactly the topic list; the windows of L1, L2 and L3 have their own names; no "?" in the setup steps; the other tests of the three pages pass, and only assertions on changed words change [L1]
- [x] 2.4 Browser tests, three engines, fake GitHub: "Nothing before the click" on every section (INV1), "One text for one click", "Keyboard only", "Small phone" in both themes, "Screen reader" (live region and `lang`), the longest French text. Verify: they pass under the real policy, not bypassed; axe finds nothing [L1]
- [x] 2.5 Build and size, with the gate: `cargo test -p api --test ui_budget -- --nocapture`. Verify: about 97,960 B of 102,400 B (built: 98,826 B), figure recorded in F15; correct the size line of `size.mjs`, which must say that it is not the gate's figure [L1]

## 3. Reviews

- [x] 3.1 Readability of the 26 texts and the three shortened pages, by a fresh agent briefed as a non-technical reader, in both languages: the French is written as French, and says the same as the English. Verify: findings fixed. 2026-12-23: texts read, eleven findings folded in the texts and in `docs/load-shedding.md`. **Still to do:** read the three pages and the texts in the real window, at the latest with 4.1
- [x] 3.2 Code review by a read-only `web-ui-dev`: INV1 to INV6, and that every statement that left a page is in its help text. Verify: findings fixed

## 4. Owner

- [x] 4.1 After the merge, on a phone with the test charger: open five "?" in French, follow a guide link, come back to a form being typed. Then the same with the Internet of the network cut. Verify: texts, failure text, form kept [L3]
  - 2026-12-23, first finding of the owner on .147: the page behind a short help text scrolled. Fixed for every window of the UI (`App.svelte`), e2e test in three browsers
  - 2026-12-23: the owner reports the help OK on .147 (image ebe2c3f, before the scroll fix). The report does not detail the part without Internet: 4.2 covers the failure text
- [ ] 4.2 On a bench board with its access point on, open a "?" on Measurements from a phone without mobile data. Verify: failure text within 10 s, page still live (F12) [L3]
- [x] 4.3 Protect the tags `v*` on GitHub (R2). 2026-12-23: ruleset active on `refs/tags/v*`, update, deletion and force push refused, no bypass (read back through the API)

## 5. Documentation

- [x] 5.1 `firmware/esp32/README.md`: a version is a tag `vX.Y.Z` on a clean commit, pushed before its image; publish only an image whose build printed `help: vX.Y.Z`. `web-ui/README.md`: how to add a "?" and its two files. Verify: read by the reviewer of 3.2
- [x] 5.2 The two guides: the label "Power limit (W or VA)", "W or VA" in the table of the measurements, and why 1 VA counts as 1 W in one place each. Same merge as 2.3. Verify: no guide quotes the old label; `node web-ui/scripts/help.mjs`

## Workflow follow-up

- Archive with `README.md`: the `docs/` line of "Repository layout", the size figure.
- `m2-solar-divert`: keep the exception of this change in its delta on the size budget; add its topics (`solar`, `battery_power`, `solar_power`) with both languages in its UI task; one short line per field, "W or VA" on its power fields; its UI size estimate in the gate's figures (F15).
