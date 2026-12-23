# Design: m2-online-help

Not on the safety path: no request to Nova, and in the firmware only the build scripts change. One point needs care, the short lines (D8). Reviewed 2026-12-23 (task 0.1); findings and two owner decisions folded.

## Context

See proposal.md. Touched: `web-ui`, `docs/` with `docs/help/` (new), `tools/check.sh`, one workflow, `firmware/esp32/build.rs` and `build.sh`. Based on `m2-measurements-page` as committed (`ca316044`): its mark "Refused by Load shedding" and the `factor` of recipe A are kept and used by the help.

## Facts

Read or measured 2026-12-23. "Prototype" is a throwaway build of D1 to D8, all buttons and both languages included, deleted. F15 is its second version, with 13 topics and the short lines; the browser run of F16 used the first, with 11. Browsers: the three of Playwright 1.66.0 (Chromium, Firefox, WebKit); WebKit is not Safari itself.

| # | Fact | Evidence |
|---|---|---|
| F1 | `raw.githubusercontent.com` answers 200 with `text/plain`, `access-control-allow-origin: *`, `nosniff`, `cache-control: max-age=300` | `curl` on another public repository [L1] |
| F2 | A missing file and a missing tag both answer 404, **with** the same CORS header, so the page can read the status | same; confirmed in the three browsers [L1] |
| F3 | From an `http://` page under Nova's exact policy, the read works in the three browsers, chunk by chunk. An answer without the CORS header (a portal), a refused connection and an abort all reject | probe page served with the policy [L1] |
| F4 | GitHub receives the address of the page in `Origin` (`http://<address or name of the charger>`), no cookie and no `Referer` path. The browser sends `Origin` whatever the options of `fetch` | same probe, with `no-referrer` set [L1] |
| F5 | The policy has no `connect-src`, and the `http-server` spec forbids one: the event stream may use `ws:`, `wss:` and any port behind a proxy | `crates/api/src/ui.rs:8-13`; `openspec/specs/http-server/spec.md`, "UI responses forbid foreign and inline scripts" |
| F6 | The end page of the setup reads the station address, another origin, unknown when the policy is built | `web-ui/src/EndPage.svelte:64` |
| F7 | The `info` message carries `build`, the output of `git describe --always --dirty --abbrev=7` (at most 48 characters) | `firmware/esp32/build.rs:248-272`; `firmware/esp32/src/http.rs:924-935` |
| F8 | Today a lightweight tag is ignored. With `--tags` alone, another tag on the commit can win (`bench` instead of `v0.1.0`); with `--match 'v[0-9]*'` it cannot. `--exact-match` gives `v0.1.0`, or `v0.1.0-dirty`, or fails when the commit has no such tag | `git` in a scratch repository [L1] |
| F8b | A tag changes neither `HEAD` nor its log, the only `git` files the build script watches. Build, tag, build again: the image keeps the hash, so it would read `main` without a word | same [L1]; `firmware/esp32/build.rs:285-294` |
| F8c | The version also sits in the app descriptor of the image, byte 48, 32 bytes; a longer one is cut silently. `0.0.0+v0.1.0-12-g7ba6355-dirty` is already 30 | read from `dist/nova-release-esp32.bin` [L1]; `esp-bootloader-esp-idf` 0.7.0 `src/lib.rs:357-369` |
| F9 | The UI assets are committed, and CI rebuilds them byte for byte. A version baked into the UI would have to be known before its tag exists | `.github/workflows/ci.yml`, job `ui` |
| F10 | CI skips a push that changes only `docs/**`; `tools/check.sh` ignores `docs/` too | `ci.yml:5-10`; `tools/check.sh:36-47` |
| F11 | `ChargeDialog.svelte` already gives a modal window with a title, a close button, focus kept inside and returned to the opener, a bottom sheet on a phone. Its content exists only while it is open | `web-ui/src/ChargeDialog.svelte` |
| F12 | The setup access point answers every name with its own address (TTL 10 s). Nova has no listener on port 443; smoltcp then answers a reset | `crates/api/src/captive.rs:16-36`; `smoltcp` 0.13.1 `src/iface/interface/tcp.rs:52-54`. On the unit: **unverified**, task 4.2. No decision rests on it: D5 covers an answer, a refusal and a silence |
| F13 | A `const` array that only gives its type is absent from the built `app.js` | prototype [L1] |
| F14 | Node runs a `.ts` file that has only erasable types. The check can use the parser of the UI itself | ran on 24.22.1 [L1]; on by default from 22.18 (Node changelog), **not run on 22**: task 1.1 checks it in CI |
| F15 | UI size with the compressor of the gate (zopfli, `firmware/esp32/ui_pack.rs`): before this change **97,349 B** of 102,400 B; **built, task 2.5: 98,826 B**, 3,574 B stay free. That is 1,477 B more, above the 608 B that the prototype added (97,298 to 97,906 B); the difference was not broken down. `size.mjs` (zlib) says about 4,100 B more for the same build: it is only early feedback, about 4,100 B too high | both compressors on the builds [L1] |
| F16 | At 360x640 in French the window works in the three browsers: one request, focus on "Close" then back to "?", typed text kept, HTML shown as characters, English fallback marked `lang="en"` | prototype, with a fake GitHub [L1] |
| F17 | The repository is public: its address answers without an account | GitHub API, 200 without credentials |
| F18 | The project counts 1 VA as 1 W. For a **measured** value, a VA is at least a W, so load shedding can only be more careful. For a **limit** this reason does not hold (a limit in VA with a meter in W is slightly generous): the help says there that the two are very close in a home | `docs/load-shedding.md:85`; `docs/mqtt-meter-recipe.md`, recipe A notes |
| F19 | At 360x640 in French the three shortened pages do not scroll sideways. The accessibility check finds one fault, on Load shedding, that exists today: an `h3` right after the `h1` | prototype and current build, Chromium [L1]; `web-ui/src/SheddingStatus.svelte:30` |

No probe is left before the review: F1 to F4, F8 and F15 were the ones that decisions needed.

## Goals / Non-Goals

**Goals:** short pages, help where it is needed, nothing through the firmware, nothing downloaded that can act.

**Non-Goals:** a Markdown engine, a help index, offline help, an own cache, a setting to turn help off.

## Decisions

### D1. One file per topic, a tiny subset of Markdown

`docs/help/<language>/<topic>.md`. Example, `docs/help/en/grid_power.md`:

```markdown
# Grid power

The power of the **whole house**, car included, in watts.

- Positive: the house takes power from the grid.
- Negative: it sends power to the grid.

[Full guide](../../mqtt-meter-recipe.md#1-the-contract-one-raw-number-per-topic)
```

The rules, all of them:

1. Blocks are separated by one empty line.
2. The first block is `# ` and a title. It is for readers on GitHub and marks a real help file; the window shows the name of the setting instead.
3. The last block is one link `[text](../../<guide>.md#<section>)`. Each language writes its own text and target: the French file says "Guide complet (en anglais)", and will name the French guide the day it exists.
4. In between, a block that starts with `- ` is a list, any other is a paragraph. `**bold**` works in both.

The files read well on GitHub, and translators need no tool. Rejected: JSON (poor to write and translate); a Markdown library (size, and it produces HTML).

### D2. The window builds text nodes only

The text is cut with `split`, and Svelte writes each part as a text node in `<p>`, `<li>` or `<strong>`. No `{@html}`, no `innerHTML`; the lint already refuses both. A file cannot name an element, an attribute or an address. The worst a file can do is show wrong words.

The guide link is not taken from the file: the page writes `https://github.com/KipK/openevse-nova/blob/<ref>/docs/` and adds only a name matched by `^[\w/-]+\.md#[^\s()]+$`. The part before `#` can neither leave `docs/` nor name another site; what follows `#` only chooses a section, accents allowed for translated guides. Otherwise the whole text is refused. The link opens in a new tab without `opener`, so an unsaved form stays.

Keeping the link in the file, rather than in a table in the UI, keeps one source, and lets a translated guide replace the English one without a new firmware.

### D3. Topic names

A topic is a fixed name in one list of the UI code. The type checker refuses a button with another name; the list costs no byte (F13). On the Measurements page the topic is the name of the quantity without its phase, the rule that the hints already follow, so `battery_power` and `solar_power` fit later. The path uses the language code of the UI, so a new language or a language pack only needs its folder.

### D4. Which version

The page takes `build` from the last `info` message (F7). `vX.Y.Z` alone gives that tag, anything else gives `main`. Without any `info` it is `main`; the "?" pages open only after an unlock, when `info` has normally arrived.

- **The build script** asks `git` for the exact tag first (`--exact-match --tags --match 'v[0-9]*' --exclude '*-*'`, F8), annotated or not, a pre-release tag such as `v0.1.0-rc1` left out, and otherwise gives the hash as today (`--exclude '*'`, so that a tag further back does not enter the name). The hash form never contains a tag name, so the version stays within 32 bytes after the first tag (F8c). It runs again when tags change (`refs/tags`, `packed-refs`), and when the tree turns dirty or clean outside `src` (`build.sh` passes `NOVA_TREE_STATE`).
- **`build.sh release` prints `help: v0.1.0` or `help: main`**, read from the app descriptor of the image it just wrote, not asked to `git` again: a stale build then shows. It does not fail on `main`, since most release images are not published.
- **A release needs a tag `vX.Y.Z` on a clean commit, pushed before the image is published.** Written in `firmware/esp32/README.md`, with the line to look for.
- **The tag does not exist on GitHub:** 404, then the failure text. No second try on `main`: it could describe another version without saying so, and pushing the tag repairs every unit at once.
- **A mistake in a published help text** stays until the next version. Accepted: moving a tag is worse.
- Rejected: a version baked into the UI at build time (F9: one more release step, wrong when forgotten); the commit hash (a local build has none on GitHub).

### D5. The request and its limits

One plain `fetch`, outside the queue that serves Nova: another host, no slot of the charger used.

| Limit | Value | Why |
|---|---|---|
| Time | 10 s for everything, the English fallback included | Long enough for a slow phone, short enough to be read as a failure |
| Size | Reading stops at 4,096 characters. The check allows 1,500 | An endless answer must not fill the phone's memory |
| Status | Not 2xx in the UI language: try English. Then failure | F2: a missing translation is a 404 |
| Content | Must start with `# ` and end with a valid guide link | A portal that answers HTML with a 200 is refused by the browser over HTTPS or for want of CORS (F3), and by this rule if it passes |

**One failure text for all:** "This help is on the Internet, and this device could not get it." It is true in each case, and the user can do nothing different. Rejected: one text per cause (size, no use). There is no retry button: closing and opening tries again.

A failure is not reported to the connection state: it says nothing about Nova.

### D6. Caching

None of our own. The browser keeps a file 5 minutes (F1). Browser storage stays limited to language and theme, as the lint requires.

### D7. Privacy, and the policy

GitHub sees the user's Internet address and the address of the page (F4), on a click only. The last line of the window names the source, always, failure included: "This help comes from GitHub." The owner removed the end of that sentence, which named the two addresses (2026-12-23). Rejected: a consent before the first help (a stored choice and one more window, for what any link to GitHub does too).

**The Content-Security-Policy does not change.** Naming `raw.githubusercontent.com` needs a `connect-src`, which would then have to list everything else the page reaches: the event stream in both schemes and any port behind a proxy (F5), and the station address of the end page, unknown in advance (F6). The list would end as `http: https: ws: wss:`, which protects nothing. It would also touch the constant, its test, the `http-server` spec and the L2 suite. What protects is that no foreign script can run (`script-src 'self'`) and that a file only gives text (D2). Instead, a browser test counts the foreign requests: none before a click, one after.

### D8. Buttons, window and texts

- `Help.svelte`: the button beside a label or a heading, and `ChargeDialog` (F11), titled with the name of the setting. The button is 44 px, named "Help: Grid power". The content is a live region.
- The three current rows share one topic: the window's identifier must be unique per button, not per topic, or L2 and L3 would be announced as L1.
- **No button in the setup steps**, which run on the access point. A settings page opened through the access point shows the button and, without Internet, the failure text.

**One short line per field** (owner, 2026-12-23), at most 90 characters: what to know to type the right thing without Internet. The aim is readability; size asks for nothing (F15).

| Field | English | French |
|---|---|---|
| Measurements, top | Topic: the name under which one value is sent. | Topic : nom sous lequel une valeur est envoyée. |
| Grid power | In W or VA (not kW), car included. Positive = taken from the grid. | En W ou VA (pas en kW), voiture comprise. Positif = pris au réseau. |
| Voltage | Optional, in V. What the charger receives, for example 230 or 240, not 120 or 400. | Facultatif, en V. Celle que reçoit la borne, par exemple 230 ou 240, pas 120 ni 400. |
| Currents | In A, car included. | En A, voiture comprise. |
| Power limit received | Optional. Enter a topic, not a number. Value in W or VA, as a retained message. | Facultatif. Indiquez un topic, pas un nombre. Valeur en W ou VA, en message retenu. |
| Use retained values | Leave off, even with a received limit. | Laissez décoché, même avec une limite reçue. |
| Client id | Empty: default name. Otherwise up to 23 letters, digits, _ or -. | Vide : nom par défaut. Sinon 23 lettres, chiffres, _ ou - au plus. |
| Load shedding, limits | Fill in at least one limit. | Remplissez au moins une limite. |
| Power limit (W or VA) / Limite de puissance (W ou VA) | Whole house, car included. 9 kVA: 9000. | Toute la maison, voiture comprise. 9 kVA : 9000. |
| Current limit per phase, three phases | Car included. 3 × 25 A main breaker: 25. | Voiture comprise. Disjoncteur général 3 × 25 A : 25. |
| Current limit per phase, one phase | If your meter gives only amps. 45 A main breaker: 45. | Si votre compteur ne donne que des ampères. Disjoncteur général 45 A : 45. |
| Meter value is too old after | About 3 times the time between two values: 90 for 30 s. | Environ 3 fois le temps entre deux valeurs : 90 pour 30 s. |
| When meter values stop arriving | 6 A = 1400 W, or 4100 W on three phases. If in doubt, pause. | 6 A = 1400 W, ou 4100 W en triphasé. Dans le doute, la pause. |
| Wait before raising the current | Keep 60: shorter, the house can go over the limit. | Gardez 60 : plus court, la maison peut dépasser la limite. |

- **Voltage, same numbers in both languages:** French is also spoken where chargers get 240 V. The help says which value belongs to which region: naming them in the line would pass 90 characters in French. "Phase to neutral" would lead the owner of a US 240 V charger to send 120 V, and the car could take 50 A instead of 26.
- **"Main breaker", not "breaker":** the charger has its own, often larger than one phase of the house.
- **`mqtt.intro` is removed** (topic `mqtt`). The switch of load shedding keeps one sentence, the only text of the page while the option is off: "Slows or pauses charging so the house stays within your supply." / "Ralentit ou met en pause la charge pour ne pas dépasser votre abonnement." The password lines, the base topic line and `mqtt.try_311` stay: they are a state, a short line and a diagnosis.
- **Whole, unchanged:** live values in words, the warning before a save, refusals, notices, lost settings.
- Rejected: hiding the line too, with the "?" alone. Without Internet, nothing would then tell W from kW.

**W or VA** (decided by the owner, 2026-12-23). A Linky gives VA, and its owner must not think that the value is wrong. Labels and lines of the power fields say "W or VA" / "W ou VA". "W/VA" is refused, it reads as a division. Displayed values stay in W. The help of `grid_power`, `grid_power_limit` and `power_limit` says why 1 VA counts as 1 W (F18). `battery_power` and `solar_power` will follow. The guides quote the label "Power limit (W)" and must follow in the same merge.

### D9. The check

`web-ui/scripts/help.mjs`, plain Node, no package. It imports the topic list and the parser of the UI (F14), so the check and the window cannot disagree. For each topic and each language folder:

- English and French exist; another language may be partial; no file without a topic;
- the parser accepts the file; at most 1,500 characters; no sign that the window would show raw: `<`, a backquote, `|`, `>`, a second `#` line, a numbered list, another link, an unpaired `**`, `*italic*` or `_italic_`, a `* item`, a `- ` line inside a paragraph (a list needs its empty line); no CR;
- the guide exists and has the section. Section names follow GitHub's rule: lower case, punctuation removed, spaces to hyphens, letters with accents kept, `-1` for a repeated heading, code blocks skipped. The links already in the guides are the test data. Each language is checked on its own: a translated guide has other headings.

A topic that no button uses is found by a test, not by the script: it renders the three pages with every row and setting, and compares the buttons with the topic list.

The script is part of `npm run check` (job `ui`). Because CI skips `docs/` (F10), a small workflow `docs.yml` runs it alone on `docs/**`, without `npm ci`. `tools/check.sh` gets an area `help` that runs only the script when `docs/` changes. Rejected: removing `docs/**` from the ignored paths of `ci.yml`, which would run every job for a comma.

## First topics (13)

| Topic | Beside | What it answers | Guide section |
|---|---|---|---|
| `measurements` | Measurements, group title | What is a topic (one plain number), which rows do I need, leave the others empty, in which order | recipe, `#choose-the-measurements` |
| `grid_power` | Grid power | Which value to send; for a power limit only; wrong direction and kW, with `factor` of recipe A; why 1 VA counts as 1 W | recipe, `#2-recipe-a-home-assistant-automation-recommended-for-json-only-sources` |
| `grid_voltage` | Voltage | Which voltage, why 120 V or 400 V is wrong, its two uses, what applies without it | recipe, `#6-voltage` |
| `grid_current` | Each current row | When it is needed, which phase, amps that arrive late | recipe, `#7-late-values` |
| `grid_power_limit` | Power limit received | It only lowers the limit; what applies until it arrives; why retained: a save or a restart forgets it; W or VA | recipe, `#5-power-limit-topic-optional` |
| `use_retained` | Use retained values | What an old value is, why to leave this off | recipe, `#retained-measurements` |
| `mqtt` | Enable MQTT | What a broker is, what to type, when to choose 3.1.1, what the ignored messages are | recipe, `#connect` |
| `shedding` | Enable load shedding | What it does and does not do, the order of the steps, which limit to choose | load shedding, `#quick-setup` |
| `power_limit` | Power limit | The power of the subscription, kVA to W, why 1 VA counts as 1 W | load shedding, `#quick-setup` |
| `current_limit` | Current limit per phase | When to use it, when to leave it empty | load shedding, `#the-other-settings` |
| `refresh_delay` | Meter value is too old after | How to find the time between two values, what a longer or shorter delay does | load shedding, `#the-other-settings` |
| `fallback` | When meter values stop arriving | Pause or 6 A, with the risk of each, a restart of Nova included | load shedding, `#if-the-meter-stops` |
| `rise_filter` | Wait before raising the current | Why 60, what a shorter wait does | load shedding, `#the-other-settings` |

## Failure modes, by step

S1 open; S2 request; S3 read; S4 show; S5 follow the guide link. Nothing is written or commanded at any step.

| Step | Error | Client gone or cancelled | Concurrent | Stale or wrong input |
|---|---|---|---|---|
| S1 | n/a | n/a | A window is modal: one help at a time. A load shedding notice behind it appears after it is closed | `info` missing: `main` (D4) |
| S2 | No Internet, DNS of the access point, refused, 404 twice, 5xx: failure text | Closing aborts it | A command or a refresh to Nova is not delayed (D5). Nova's state stays as it is | Tag missing: failure text, never `main` |
| S3 | Cut in the middle, 10 s, 4,096 characters: failure text, nothing partial shown | Closing aborts it, a late text is dropped | n/a: the window is modal, the language is changed on another page | HTML, empty or truncated file: refused by D1 rules 2 and 3 |
| S4 | n/a | n/a | n/a | Hostile text: characters only (D2) |
| S5 | GitHub unreachable: the new tab says so | The page keeps its form. Hidden for 60 s, it releases its stream and takes it back, as today | n/a | Section missing: excluded by D9 for one version |

A restart of Nova during a help window changes nothing for the text; the page reconnects behind it.

## Invariants (each has a test task)

- INV1. No request leaves for another host before a click on "?", on any page (2.4), and none carries a credential (2.2).
- INV2. No element, attribute or address comes from a file, for any content (1.2).
- INV3. A help window, whatever its end, changes neither a form, nor the connection state, nor the requests to Nova (2.2).
- INV4. Every "?" has a valid English and French file whose guide section exists (1.3, 1.4).
- INV5. The short lines carry the units, the direction, "car included" and the examples of "Each field keeps one short line", in both languages (2.3).
- INV6. The help version that a release build prints is the one its image reads (1.6).

## Risks / Trade-offs

- **R1. A one-line text says less.** Someone without Internet no longer reads how to flip a sign. Accepted by the owner; the live sentence ("The house sends…") still shows the fault.
- **R2. Who controls the repository controls the text.** The same people publish the firmware. Tags `v*` should be protected on GitHub (owner, task 4.3).
- **R3. A build of `main` that is older than `main`** can miss a topic that was renamed: failure text. Development builds only.
- **R4. GitHub changes its host or its headers:** the help fails with its text, the charger does not depend on it.
- **R5. `m2-solar-divert`** modifies the same requirement on the size budget: its delta must keep the exception written here. Its own fields follow the rule of one short line.

## Migration Plan

The files of `docs/help/` and the UI go to `main` in one merge, so a "?" never exists there without its text. No setting and no stored data change. Going back is an older image.
