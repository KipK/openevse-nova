# Nova web UI: mockups and design note (v3)

Status: v3, after the owner's review of v2. For validation before M1-8. No production code.

v3 changes in one paragraph: the Charge screen now hosts a **telemetry system** (data-driven tiles, each with a source, an age and a stale state, shown only when the data exists; compact two-column tiles on phone, a real dashboard on desktop), a **session stop limit** (after a duration, after an amount of energy, or at a vehicle charge level when HA/MQTT data exists) with progress, cancel and a "Limit reached" state, and a **time remaining** item with its source. The mock bar has a **data level** switch (M1 minimal, M1 everything available, M2 + HA). See "Telemetry", "Session stop limit" and "Desktop dashboard" below; the new API needs are items 17 to 27 of "Missing API data".

v2 changes in one paragraph: the UI is now an **application** (the Charge screen is one fixed screen that never scrolls; mode and limit open in a bottom sheet on phone and sit in a side column on desktop), the first run includes a **Wi-Fi scan-and-pick** flow on the provisioning access point, Settings is **split into sections** (list on phone, sidebar on desktop) with M2+ sections and an installer-only **developer zone**, and the 10 open questions of v1 now have defaults, listed below as "default, pending owner confirmation".

## How to view

Open `index.html` in a browser (no server, no network). Everything is in that one file: CSS, inline SVG icons, two inline JSON dictionaries (FR, EN, 472 keys each) and vanilla JS.

- The dark bar on top is **scaffolding**, not product UI. It picks the screen, the charge state, the controller fault code, the installer session (signed in, signed out, PIN not claimed), the feedback states (offline, stale, external data stale, 503, 504, unsaved, PIN lockout, refused claim, recovery required, all warnings, no clock, Wi-Fi join fails), the **data level** (M1 minimal, M1 everything available, M2 + HA), the **stop limit** shown (auto per level, none, duration, energy, charge level), a **milestone tags** toggle (the M1, M2 and HA tags on tiles are review annotations, not product UI), a phone frame (390×844 or 360×640) and the **M2 slot** (shows the History tab, which is hidden by default).
- The product header has FR/EN and day/night (auto, light, dark; auto follows `prefers-color-scheme`).
- Under 900 px of app width: bottom tab bar. From 900 px: sidebar. The layout uses container queries (size), so the phone frame and a real phone behave alike.
- Deep links: `index.html?screen=charge&state=limited&theme=dark&lang=en&fb=stale,busy&phone=360x640&mock=0`. Also `level=m1min|m1full|full`, `sl=auto|none|duration|energy|soc`, `ms=0` (hide milestone tags), `ltab=stop` (limit sheet tab), `sheet=limit|mode|alerts|reset|tele`, `auth=in|out|unclaimed`, `fault=<code>`. `screen`: charge, settings, history, prov-welcome, prov-pin, prov-limits, prov-scan, prov-pass, prov-connecting, prov-done, lan-pin, set-prefs, set-status, set-wifi, set-mqtt, set-ha, set-shed, set-solar, set-installer, set-system, set-about, set-dev.
- **No-scroll check:** `index.html?check=1&mock=0&phone=360x640` loops over every charge state (15, with the 12 fault codes: 26 cases), the 3 data levels, 2 stop-limit settings (auto and energy), FR and EN, with and without all alerts at once (offline, stale, external data stale, 503, 504, unsaved, all warnings, no clock), and writes `CHECK <size> cases=OK (624 renders)` (or the failing cases) in a `<pre id="chk">` at the end of the page. It also fails if any telemetry tile or the tile grid overflows on desktop.

## Charge: one fixed screen

Results of the check above, run in headless Chromium for this commit (the app area is the viewport minus header, strip and tab bar; 624 renders per size: 3 data levels x 2 stop-limit settings x 2 languages x 2 alert sets x 26 state cases):

| App area | Result |
|---|---|
| 356×636 (360×640 phone frame) | OK, all cases |
| 386×840 (390×844 phone frame) | OK |
| 900×713 and 1000×613 | not guaranteed: with every alert at once the tiles or the right column clip by a few px to about 50 px (same class of limit as v2 at 1100×473). Desktop is guaranteed from 1280×633 |
| 1280×633 (1280×720 window) | OK |
| 1280×800 | OK |
| 1440×813 | OK |
| 1920×1080 | OK |

Phone layout (top to bottom): header, one alert strip (only when needed), status card (state, measured current as the big number, "≈ kW" and kWh as secondary, requested and allowed, the reason, the **stop-limit progress** when one is active), **telemetry tiles** (two columns, see below), one primary button, two tiles (Mode, Limit), tab bar. The status card takes the remaining height. To make room, container-height rules hide the least useful lines of the status card when a stop limit is shown (the one-line explanation under the title under 900 px of height, the "requested and allowed" pair under 680 px, the stale caption, which the alert strip already says). Heights under 700 and 680 px switch to compact sizes.

- **Mode** and **Limit** tiles open a bottom sheet. The Limit sheet has − and + buttons (1 A steps), a slider, Permanent or Temporary with a duration list, and "Apply". Temporary is disabled with an explanation when the clock is not set. Esc, the close button and a tap on the dimmed area close it.
- **Alerts** are one strip with the most severe alert and "+N"; a tap opens a sheet listing all of them with details and actions (retry, restart). This keeps the Charge screen from growing when several warnings are active. The 503 busy message is a floating toast.
- **Desktop (≥ 900 px):** see "Desktop dashboard". Mode and limit sit in a right column, in place, without sheets.
- Settings and History pages scroll inside their own area. The wizard scrolls only if the content does not fit.

## Telemetry

### Principle

The Charge screen shows a small set of **tiles**. A tile is a function of the data that exists: `teleTiles(state)` in the mockup builds the list, and a tile is simply absent when its data is absent. Nothing is greyed out or "coming soon" on the Charge screen, so an M1 unit never shows empty slots, and an M2 or HA unit gets new tiles without any layout change. Each tile has the same anatomy:

- a **label** and an icon;
- the **value**, a **sub line** (detail), an optional **bar** (SOC with the vehicle's target mark, whole-home power against its limit, solar surplus used);
- its **source** (Controller, MQTT feed, Home Assistant, Nova estimate) and its **age** ("1 s ago", "4 min ago");
- a **freshness state**: fresh (green dot), or **stale** (amber dot, clock icon, "Stale, 95 s", dashed outline, dimmed value). A tile is stale when the API says so for controller values (`stale` in `measurements`, or the link is down) and when the age exceeds the expiry of its external source (mock values: 30 s for the MQTT energy feed, 15 min for vehicle data). Stale tiles stay visible, because a missing number is worse than an old number that says it is old; they are never mistaken for live values.

The milestone tag (M1, M2, HA) on tiles is a review annotation (mock bar, "milestone tags"); the product shows the source instead.

### Tile catalogue

Priority is the order on a short phone screen (1 = kept longest). "Field" is the API field the tile needs; fields marked **new** are not in `api/openapi.yaml` yet (see "Missing API data").

| # | Tile | Appears when | Milestone | Source | Field | Value and detail | Stale after |
|---|---|---|---|---|---|---|---|
| 1 | Vehicle | always | M1 | Controller | `vehicle.j1772` (**new**: `a`, `b`, `c`, `d`, null; the UI derives unplugged, plugged, waiting, charging from it and from `status.kind`) | Unplugged, Plugged in, Waiting, Charging; sub line "J1772 state C" | API `stale` |
| 2 | Time remaining | a stop limit is active and computable, or the vehicle reports an ETA while charging | M1 (duration, energy), HA (charge level, vehicle ETA) | Nova estimate or Home Assistant, shown on the tile | `session_limit.remaining_s` (**new**), or `vehicle_external.eta_s` (**new**) | "1 h 12" with the reason: "until the time limit", "to add 20 kWh at the current power", "to reach 80 %", "to the vehicle target (80 %)" | Nova: with the current measurement; HA: 15 min |
| 3 | Session time | a session exists (plugged in) and the clock or the controller counter gives it | M1 | Controller | `session_elapsed_s` (**new**) | "1:42:00" ticking each second, sub line "since 10:19" when the clock is set | API `stale` |
| 4 | Vehicle charge (SOC) | vehicle data exists and a vehicle is plugged in | HA | Home Assistant (or MQTT) | `vehicle_external.soc_pct`, `target_soc_pct`, `observed_unix_s`, `source` (**new**) | "62 %", bar with the vehicle's target mark, "Vehicle target 80 %" | 15 min (mock) |
| 5 | Load shedding | the shedding source is configured | M2 | MQTT feed | `shedding.active`, `house_power_w`, `limit_w`, `headroom_w`, `cap_ma`, `age_s` (**new**) | "Not active" or "Max 10 A" (warn tone, promoted to the front); sub line "Home 8.9 kW of 9 kW, headroom 0.1 kW"; bar of home power against the limit | source expiry, 30 s (mock) |
| 6 | Solar | the solar feed is configured | M2 | MQTT feed | `solar.production_w`, `export_w`, `surplus_used_w`, `age_s` (**new**) | "3.4 kW"; sub line "Export 0.6 kW, used 2.8 kW"; bar of surplus used | 30 s (mock) |
| 7 | Temperature | the controller reports at least one probe | M1 | Controller | `temperatures_ddegc[]` (**new**: up to 3, `$GP` reports three, absent probes must be null, not a sentinel) | the hottest probe, sub line "29.8 · 41.2 · 35.5 · 3 probes" | API `stale` |
| 8 | Lifetime energy | the controller reports it (`$GU`) | M1 | Controller | `lifetime_energy_wh` (**new**) | "1,235 kWh", sub line "Controller total" | API `stale` |

Not tiles, because the status card already carries them: measured current (`measurements.current_ma`), the "≈ kW" estimate (`current × voltage`, marked computed), session energy (`measurements.session_energy_wh`), requested and permitted current, the limit and its reason (`limits.binding`, `limits.temporary`). The **vehicle tile overlaps** the status card title on purpose: the title is Nova's decision ("Charging", "Paused"), the tile is what the car is doing (J1772 state). Open question 1.

Data levels in the mock bar, and what each shows:

| Level | Tiles | Typical unit |
|---|---|---|
| M1 minimal | Vehicle, Session time (and Time remaining if a duration or energy limit is active) | first firmware, only `$GS`, `$GG`, session counter |
| M1 everything available | + Temperature, Lifetime energy | all the controller can report |
| M2 + HA | + Vehicle charge, Load shedding, Solar, and Time remaining from the vehicle ETA | configured shedding, solar feed and vehicle data |

### Phone: one decision

**Choice: compact tiles, two columns, as many rows as the height allows, then one last tile "+N Charge data" that opens a bottom sheet with all tiles in full.** Rows: 2 under 700 px of app height, 3 under 880 px, 4 above (so 4 tiles, then 6, then 8 slots). Tiles are ordered by the priority column. A tile that needs attention moves up: an active load shedding goes first (it explains why the current is lower than asked). Stale tiles keep their rank.

Why not the three options:

| Option | Verdict | Why |
|---|---|---|
| Compact strip of chips (one row, icon and value) | rejected | the first version of this design. On 360 px only two chips fit, with no label, so a value like "62 %" needs the user to know what it is; the owner wants telemetry on the phone to be a primary feature, not a hint. |
| Swipeable pages | rejected | hides data behind a gesture that is not discoverable, conflicts with the browser's back swipe at the screen edge, and makes the screen state depend on the page position (hard to test with the no-scroll check). |
| Expandable panel | partly kept | the "+N" tile opens a **sheet** (the same pattern as mode, limit and alerts), so everything is reachable in one tap without growing the screen. |
| **Compact tiles + overflow sheet** | **chosen** | every tile has a label, a value and its age at a glance (50 px, 44 px when short, so two rows cost 106 px); the number of rows follows the height, so a tall phone shows all 8 tiles with no tap; one pattern for the overflow (sheet) shared with alerts; it degrades with the number of tiles (3 tiles fill 2 rows, 1 tile spans the row). |

The sheet lists every tile with value, detail, source and age and a short hint. The tile label is shortened on the compact tile ("SOC", "Remaining", "Temp.") and full in the sheet.

At 360×640 the status card gives up lines to make room (see "Charge: one fixed screen"). It is the tightest case and passes all 624 renders.

## Session stop limit

The limit control now has **two tabs** (a segmented control at the top of the Limit sheet on phone, the same control in the Limit card on desktop): **Current** (the existing permanent or temporary current limit) and **Stop the charge** (new).

- **One active stop limit at a time.** Choosing a new one replaces the old one ("One stop limit at a time: a new one replaces the old"). It is not a cap on current: it ends the charge.
- Three kinds, in a segmented control:

| Kind | Needs | Milestone | Editor | Progress shown |
|---|---|---|---|---|
| **Duration** ("charge for 2 h") | nothing: the controller timer and Nova's clock | M1 | list 30 min to 8 h, counted from when it is applied, **charging time** | "1 h 12 left of 2 h", bar |
| **Energy** ("add 20 kWh") | session energy, already in `measurements` | M1 | list 5 to 60 kWh, counted from when it is applied | "12.4 kWh of 20 kWh added", bar; time remaining = energy left ÷ current power |
| **Charge level** ("stop at 80 %") | vehicle SOC from HA or MQTT | HA | slider 50 to 100 %, steps of 5 | "62 % → stop at 80 %", bar; time remaining = vehicle ETA |

- **Energy fits naturally** (owner's question): it needs no hardware beyond what M1 reads, the session energy is already on the status card, and it is the usual way to cap a charge for a tariff or a fuse. I recommend keeping it, in M1, next to duration.
- **Charge level without vehicle data:** the segment is **disabled** with a lock icon, and a line under it says "Charge level needs vehicle data (Home Assistant or MQTT). Not configured." with a button to the Home Assistant settings page. It is also disabled in the mock when the data level is below M2 + HA.
- **If vehicle data goes stale while a charge-level limit is active:** not drawn in the mock; the proposed rule is that the limit is not trusted, the SOC tile shows stale, and Nova keeps charging (the vehicle stops by itself at its own target) and shows a warning. Open question 4.
- **On the Charge screen:** a strip inside the status card with a flag icon, the progress line, a progress bar and a cancel button (44 px, labelled "Cancel the stop limit"). Tapping the text opens the Limit sheet on the Stop tab. It exists only while a limit is active.
- **Cancel:** the cancel button on the strip, or "Cancel the stop limit" in the Stop tab. A toast confirms.
- **When it is reached:** the charge stops (`status.kind` = `paused`, `paused_by` = `session_limit`). The Charge screen shows the state **"Limit reached"** (check icon, info tone), "Charging stopped: the session limit was reached.", the strip in its final state ("Stopped at 80 %"), and one primary action: **"Resume without limit"** (it cancels the limit and starts the minimum-off countdown). Setting a new limit from the Stop tab while in this state resumes with the new limit. The state is in the mock state switcher ("stop limit reached").

## Desktop dashboard

Designed at 1280×800 and 1920×1080, checked from 1280×633 up. The app area is a grid with two columns: the left one (flexible) holds the status card and the telemetry, the right one (26 % of the width, 320 to 440 px) holds the controls for the full height.

- **Status card, wide form.** Three zones on one row: title, one-line state and reason (left); the measured current as a big number with "≈ kW" and session energy (middle, 3 to 5.5 rem depending on height); requested and permitted current and the primary button (right). The stop-limit strip spans the full width of the card below them. The card is about 130 px high (190 with a stop limit), not a stretched card.
- **Telemetry grid** under it: it fills the remaining height. Columns follow the tile count and the width (2 columns up to 4 tiles, 3 up to 6, 4 above, or 3 under 1500 px wide when the height allows), rows share the height; the last tile spans the leftover columns so no cell is empty. Tile value size scales with the height (1.25 to 2.5 rem). A row never grows beyond 280 px.
- **Data sources card** (controller link, clock, Wi-Fi, energy feed, vehicle data, each with its milestone tag, state and age; "Not configured" with a "Set up" button when a source is missing). It appears **only if there is room** for it while keeping every tile at 130 px or more (the mockup measures and hides it otherwise). It is the filler that avoids a void when there are few tiles, and the place where an M1 user learns that more data exists (the Set up buttons point to the MQTT and Home Assistant pages).
- **Controls column:** the Mode card (2×2 options, with their descriptions when the height is 900 px or more) and one Limit card with the Current and Stop tabs. Under 700 px of height the paddings and the card titles shrink.
- With **few tiles** (M1 minimal at 1280×800) the two tiles are large because there is nothing else to show and no source card fits; the alternative (leaving the space empty) was worse. At 1920×1080 the same level adds the data sources card.

## Charge states in the mock

The state switcher now has 15 entries. New: **charging, load shedding (M2)** (limit reason "load shedding (10 A)", shedding tile active, `limits.binding` = `shedding`) and **stop limit reached**. The Charge screen at each data level, size by size, is checked by `?check=1` (phone sizes and desktop sizes listed above) and was reviewed in screenshots at 360×640, 390×844, 1280×800 and 1920×1080 for the three levels.

## Screens and the API fields they use

| Screen | Fields |
|---|---|
| Charge | `status.kind/paused_by/fault_state` (+ `paused_by: session_limit`), telemetry tiles and `session_limit` (see "Telemetry" and items 17 to 27), `link`, `measurements.current_ma/voltage_mv/session_energy_wh`, `requested`, `limits.*`, `closed_gates`, `resume_in_ms`, `installer.commissioned`, `clock.state`, `mode`, commands mode, permanent and temporary limit, clear, pause, resume |
| Alerts strip | `link`, `measurements.*.stale`, `warnings[]`, 503, 504, WebSocket state |
| First run (AP or LAN) | `?portal` page (client side), `installer.pin_status`, `POST /auth/pin`, `PUT /installer/limits`, then Wi-Fi through `POST /installer/wifi-join`, then the end page from `info.network.station` and `.join` |
| Settings, Wi-Fi | `POST /installer/wifi-scan`, `POST /installer/wifi-join` (the network is set by the join only; the join's outcome is `info.network.join`), `GET /installer/system` (`wifi_ssid`, `wifi_psk_set`, read only), `info.network` |
| Settings, System | `/installer/system` (`hostname`, `extra_host_names`, `nominal_voltage_mv`, `sntp_server`; no Wi-Fi field), `/installer/restart`, `/installer/factory-reset` |
| Settings, Installer | `/installer/limits` (`max_current_ma`, `saved`, `apply_pending`), `/auth/pin` change |
| Settings, Status | `warnings[]`, `link`, `clock`, `temperature_ddegc`, `controller_capacity_ma`, `events_dropped`, `seq`, `button_owned` |
| Settings, About | `GET /info`, UI version and loaded language (client side) |
| Settings, Developer | none yet (new endpoints, see below) |
| MQTT, Home Assistant, Load shedding, Solar | none (M2+, low-fidelity previews with plausible fields) |

Honesty notes: the kW figure is `current × voltage` and is labelled "≈" (tooltip: computed). There is no vehicle name, no per-phase data, no graph, no decorative illustration. The reason for a limit or pause is always on the status card. There is exactly one primary action per state (pause, resume, cancel the resume, switch to Normal, or set up the charger) and none when nothing can be done (disconnected, fault, link down).

## Settings: sections, not one page

Phone: Settings shows a list of sections grouped under small headings; a tap opens a full-screen page with a back button. Desktop: the list is a second column and the page is the third. Each row shows an icon, a name, a one-line description, and badges: a lock for installer-level pages, "M2+" for later ones, a count for warnings.

| Group | Section | Access | State |
|---|---|---|---|
| You | Preferences (theme, language, language download preview) | open | v1 |
| You | Status and warnings | open | v1 |
| You | About | open | v1 |
| Network and system | Wi-Fi (current connection, scan, pick, hidden network, password keep or change) | installer | v1 |
| Network and system | System (host names, voltage, SNTP, restart, factory reset) | installer | v1 |
| Charging | Installer (limits and commissioning, PIN change) | installer | v1 |
| Charging | Load shedding | installer | M2+ preview |
| Charging | Solar | installer | M2+ preview |
| Integrations | MQTT | installer | M2+ preview |
| Integrations | Home Assistant ("maybe") | installer | M2+ preview |
| Advanced | Developer zone | installer | v1, discreet |

- Installer pages ask for the PIN first (login card with lockout and recovery cases), or send an unclaimed unit to first run.
- The **developer zone** is last, in a separate group, with a muted, smaller row and a banner "Installer only". It shows heap free, minimum ever and largest block; uptime; reset reason; firmware build and commit; boot slot; storage used; per-task minimum free stack; RAPI link statistics (controller version, frames sent and received, timeouts, checksum errors, resyncs, last round trip); and a log tail with a copy button. Values are mock data.
- The M2+ pages are disabled forms with a banner "Planned for a later version": MQTT (enable, broker, port, user, password, base topic), Home Assistant (discovery on or off, prefix, device name), load shedding (source, whole-home maximum, reserve, reaction delay, fallback current), solar (source, start and stop surplus, minimum charge time, minimum current).
- The wizard and the Wi-Fi page both write the same `installer/system` record, so the UI must read, modify and write it back (see missing API data).

## First run, with Wi-Fi

On a fresh unit the phone joins the Nova access point (WPA2, per-unit password, see api D12) and opens the UI. The wizard is full screen with no tab bar; the header shows "Setup access point".

1. **Welcome:** says what will happen and that the phone will be disconnected from this network at the end.
2. **PIN:** claim the installer PIN (6 to 32 characters, confirm, reveal). A refused claim shows the "possible compromise, erase over USB" alert.
3. **Limits:** the maximum current (commissioning), with the "charging starts after 60 s" note.
4. **Wi-Fi, scan and pick:** "Search" lists the networks (name, signal bars and the dBm and a word, secured or open with an icon and text) sorted by signal, plus "Other network…" for a hidden one. Scanning shows a spinner. "Skip, keep the current network" is offered.
5. **Wi-Fi, password:** shows the chosen network, the password field (not for an open network, with a note), and for a hidden network a name field. Same screen from Settings, Wi-Fi.
6. **Connecting:** progress steps, a failure state (wrong password or not found, nothing changed, Try again).
7. **Done:** "Now join <network> on your phone", then the two addresses to open: `http://<hostname>.local` and the IP.

Wi-Fi is last on purpose: it is the one step that cuts the phone's connection. From the LAN (the Charge card "Set up the charger") the wizard has only PIN, Limits and Done. Settings, Wi-Fi reuses the same scan-and-pick (with "leave empty to keep the current password" when the chosen network is the one in use) and then shows "Restart required".

## Design tokens

CSS custom properties on `:root`; the dark set applies from `prefers-color-scheme` unless `data-theme="light"`, or when `data-theme="dark"` is set. Contrast ratios were computed with the WCAG 2.x formula (script run during this work). Unchanged since v1.

| Token | Light | Dark | Use |
|---|---|---|---|
| `--bg` / `--surface` | #f3f5f7 / #ffffff | #0d1217 / #161d24 | page, cards |
| `--text` on surface | #14202b, 16.5:1 | #e9eef3, 14.6:1 | body |
| `--muted` on surface | #4a5865, 7.3:1 | #9fadba, 7.4:1 | secondary text (6.2:1 on `--sunken` light, 7.9:1 dark) |
| `--accent` / `--on-accent` | #0a56c4 / #fff, 6.7:1 | #6aa9ff / #04101f, 7.9:1 | primary button, links, focus |
| `--ok` on `--ok-bg` | #0b6b36 / #e2f4e8, 5.8:1 | #5fd48a / #12301f, 7.7:1 | charging |
| `--warn` on `--warn-bg` | #7a4a00 / #fff1d1, 6.7:1 | #f3bd55 / #38290a, 8.2:1 | limited, paused, unsaved |
| `--danger` on `--danger-bg` | #b0261b / #fde7e4, 5.7:1 | #ff8f84 / #401a17, 6.9:1 | fault, link down, errors |
| `--info` on `--info-bg` | #0a5086 / #e3f0fb, 7.2:1 | #7cc0ff / #12293d, 7.7:1 | waiting, countdown |
| `--border` (controls) on surface | #8794a1, 3.1:1 | #6f7e8c, 4.1:1 | control borders, at least 3:1 (WCAG 1.4.11) |

All text pairs are at least 4.5:1 (AA). `--line` is a decorative divider.

- **Spacing:** 4, 8, 12, 16, 24, 32 px. **Radius:** 8 (controls), 14 (cards), 22 (sheets).
- **Type scale:** 13, 15, 16, 20, 28, 52 px (hero number 36 px on small heights, 68 px on desktop), system font stack, tabular numerals.
- **Touch:** 48 px buttons and fields (44 px when the height is under 680 px), 44 px minimum for chips, tabs, segments, steppers, icon buttons and sheet options (60 px); the tab bar is 56 px (50 px when short).

## Components (inventory)

Shell: AppHeader (brand, hostname, ConnPill, LangSwitch, ThemeButton), TabBar and SideNav, AlertStrip, Toast, Sheet (bottom on phone, centred on desktop).
Charge: TelemetryTile (wide), CompactTile (phone), TileSheet, DataSourcesCard, StopLimitStrip (progress, cancel), StopLimitEditor (kind segments, value, apply, cancel), LimitTabs, StatusCard (status icon and label, measured number, secondary kW and kWh, requested and allowed, reason), PrimaryAction, Tile (Mode, Limit), OptionList (mode), Stepper with RangeSlider, Segmented (radio group), DurationSelect.
Settings: SectionList (group heading, row with badges), SectionPage with back button, SessionBar, KeyValueList, LogView (monospace, scrollable).
Wi-Fi: NetworkList and NetworkRow (signal bars, name, security pill), HiddenNetworkRow, PasswordField with reveal, Spinner, ProgressSteps.
Forms: Field (label, input, hint, error), ChipList (extra host names), ReadOnlyField, Steps (wizard), Banner (tones).
Misc: Badge (M2+, Preview), Pill, Skeleton, M2Preview (disabled form).
Icons: about 46 inline SVG symbols in a sprite, stroke style, always paired with text. The signal bars are drawn in code (four rects).

## Navigation model

- **Phone:** bottom tab bar with **Charge** and **Settings** in v1. A third slot, **History**, exists in the navigation and in the code and is hidden until M2 (the "M2 slot" switch in the mock bar shows it between the two). Settings is a list, then a section page.
- **Desktop:** the same destinations in a left sidebar; Settings adds the section list as a second column.
- **Wizard:** full screen, no tab bar, used for the first run only.
- Charge is never scrolled; Settings, History and the wizard scroll inside their own area.

## CSS approach: recommendation

**Recommendation: home-made CSS, token-based. No framework.** Unchanged since v1; the stylesheet grew with the new components.

Measured with `gzip -9` on files from jsDelivr (2026-12-08), and on this mockup:

| Option | Raw | gzip |
|---|---|---|
| Pico.css 2.0.6 (`pico.min.css`) | 82.2 KB | 11.5 KB |
| Pico.css classless | 70.2 KB | 10.2 KB |
| Bulma 1.0.2 | 677 KB | 65 KB |
| water.css 2.1.1 | 22.7 KB | 3.6 KB |
| simple.css 2.3.0 | 8.7 KB | 2.6 KB |
| mvp.css 1.17.2 | 10.2 KB | 2.6 KB |
| **This mockup's whole stylesheet** (tokens, about 75 components, both themes, layouts; whitespace-minified by a regex) | 27.6 KB | **5.9 KB** |

Reasoning: Pico costs 10 to 11 KB gzip, more than twice the whole stylesheet, and styles generic HTML, while this UI is almost all custom components (sheets, tiles, network list, segmented controls) that no framework provides. The classless micro-frameworks are cheap but clash with the AA-checked tokens and have no 48 px touch targets. Utility frameworks add a build step for a small app.

## Browser baseline

Owner target: Safari 16+ and Chrome 105+ (default, pending owner confirmation). The mockup uses container queries with `container-type: size` (Chrome 105, Safari 16.0), `:focus-visible`, `inset`, `??`, `Intl.RelativeTimeFormat` and `Intl.PluralRules`. `100dvh` has a `100vh` fallback declared first. `<dialog>` is no longer used (sheets are plain elements with `role="dialog"`, so they stay inside the phone frame). Not checked on real Safari.

## Size estimate against 100 KB gzip

| Part | Estimate (gzip) | Basis |
|---|---|---|
| Svelte 5 runtime, tree-shaken | 12 to 18 KB | typical small-app figure, unverified for this build |
| App components and logic (stores, WS and API clients, wizard, 11 settings pages, Wi-Fi picker, sheets) | 30 to 42 KB | the mockup's un-minified JS (state, rendering, mock data, self-check) is 16 KB gzip, but the real app has client code for about 20 endpoints and validation |
| CSS | 6 to 7 KB | measured 5.9 KB |
| Icons | 2 KB | about 40 symbols |
| i18n loader | about 1 KB | 40 lines |
| Language pack, **one loaded at a time** | FR 8.2 KB, EN 7.3 KB (472 keys, including the M2 previews and the telemetry and stop-limit strings) | measured on the inline dictionaries; EN is bundled as fallback, the other is loaded on demand |
| **Total, first load** | **about 60 to 80 KB** | leaves 20 KB or more of margin; a second bundled language adds about 7 KB |

v2 is heavier than v1 (50 to 70 KB) because of the wizard, 11 pages and the larger dictionary. If the budget gets tight: the M2 preview pages (about 40 keys and one function) can be dropped from the v1 build, and the developer zone can be lazy-loaded. Everything must be measured with the real build; these figures are a plan, not a result.

## i18n proposal

### File layout

```text
ui/i18n/en.json     # source of truth, also the fallback, always compiled in
ui/i18n/fr.json
ui/i18n/<code>.json # community languages: in the repo, not necessarily on flash
```

The device serves packs as static files `/i18n/<code>.json` (gzip-encoded, long cache keyed by build). `en` is bundled into the JS (fallback); the selected language is loaded on demand. The choice is stored in the browser only in v1 (default, pending owner confirmation) and defaults to `navigator.language`.

### Format (version 1)

```json
{
  "meta": {
    "format": 1, "code": "fr", "name": "Français", "english_name": "French",
    "dir": "ltr", "ui_version": "0.1.0", "ui_commit": "c92016e"
  },
  "strings": {
    "state.charging": "En charge",
    "state.resume": "Reprise dans {time}",
    "dur.hours.one": "{count} heure",
    "dur.hours.other": "{count} heures",
    "fault.6": "Défaut différentiel (GFCI)",
    "error.too_soon": "Trop tôt : réessayez dans {retry_after_s} s."
  }
}
```

- **Key naming:** flat, lowercase, dot-separated `area.element[.variant]`. Keys that mirror API enums use the enum value verbatim, so a new enum value only needs one new key: `state.<status.kind>`, `paused.<paused_by>`, `gate.<gate>`, `reason.binding.<cap_source>`, `link.<link>`, `warn.<warning>` (+ `.help`), `fault.<fault_state>`, `error.<error.code>` (+ `.title`, `.body`). New in v2: `sec.<section>` (+ `.d`), `grp.<group>`, `wifi.*`, `wiz.*`, `dev.*`, `m2.f.<field>`. The API returns codes and parameters, never messages (api D4), so the UI builds every error sentence from `error.<code>` and the response params.
- **Interpolation:** `{name}` only. No markup, no nested logic. Values are formatted by the UI (with `Intl`) before substitution.
- **Plurals:** CLDR suffixes `.zero .one .two .few .many .other`, chosen with `Intl.PluralRules(lang)` when a `count` param is passed; `.other` is required, and the bare key is the last fallback.
- **Numbers, units, dates:** only through `Intl`. Finding: the `unit` style of `Intl.NumberFormat` has no ampere, volt, watt or kilowatt-hour (it throws on them; only `celsius` is usable), so the UI formats the number with `Intl` and appends the SI symbol with a non-breaking space. Symbols are not translated.
- **Fallback:** key missing in the current pack, then the English pack, then the key itself.
- **`meta`:** `format`, `code` (BCP 47), `name`, `english_name`, `dir`, and `ui_version` + `ui_commit` (which UI build the keys match; a mismatch is allowed, missing keys fall back to English and the picker says "partial").

### Validation of a downloaded pack (never trust it)

1. **Size cap:** at most 32 KB raw (the FR pack is now 24.1 KB for 472 keys; a full UI could reach about 28 KB). Enforced by the downloader, by the device on upload, and by the loader.
2. `JSON.parse`; top-level keys exactly `meta` and `strings`; `meta.format` is supported; `code` matches `^[a-z]{2,3}(-[A-Z][A-Za-z]{1,3})?$` and the file name.
3. **Keys only:** every key must exist in `en.json` of the same build; unknown keys are dropped. Values are strings of at most 512 characters, without control characters.
4. **Placeholders:** the `{name}` set of a value must be a subset of the English one for that key.
5. **Rendered as text, never HTML:** values go through Svelte text interpolation or `textContent`; `{@html}` is banned for strings (lint rule). The mockup applies `esc()` to every dictionary value to model this.
6. **Pinned to the build:** the URL contains the firmware's commit (a Git commit's content is immutable). The firmware can embed a manifest `{code: sha256, size}` to check what the browser uploads (the browser cannot hash it: `crypto.subtle` needs HTTPS, and v1 is plain HTTP).
7. Worst case after all this is misleading wording, not code execution. Upload is **installer only** (default, pending owner confirmation); the preview card says so.

### Language download, later: two options

**(a) The firmware fetches the pack from GitHub.**
- Pros: the phone needs no Internet; one tap; the device checks the pack against its embedded manifest.
- Cons: needs an HTTPS client and TLS on the ESP32, planned only for M6. Costs flash (a CA root or bundle), about 40 KB RAM during the handshake, a correct clock first (SNTP), redirect and error handling, and a new outbound dependency.

**(b) The browser fetches from `raw.githubusercontent.com` at the build commit and uploads the pack to the device.**
- Pros: no TLS in the firmware; works in v1; the device only needs `PUT /api/v1/i18n/{code}` with size and manifest checks; no outbound traffic from the charger.
- Cons: the phone must have Internet; a CSP `connect-src https://raw.githubusercontent.com` exception (ideally only for that view); the UI must know the build commit; a new endpoint and storage budget.

**Recommendation: (b) first, (a) as an M6+ option.** The Preferences page shows the entry as "Preview", locked to the installer.

## Accessibility

- Touch targets: 48 px for buttons and fields, 44 px minimum for everything tappable (chips, tabs, segments, steppers, network rows 56 px, sheet options 60 px). The header icon buttons are 44 px wide and 40 px high on very short screens (header, not the thumb zone).
- Focus: `:focus-visible` 3 px outline with 2 px offset (3:1 on both themes); segmented radios show focus on their label; sheets focus their first control on opening and close with Esc.
- Reduced motion: only the Wi-Fi spinner animates, and `prefers-reduced-motion` turns it off; nothing depends on animation.
- Colour is never the only signal: every status has an icon and text; signal strength is bars plus a word plus dBm; security is a lock or warning icon plus "Secured" or "Open"; the active tab has a bar; M2+ items have a badge.
- Semantics: `role=radiogroup` and `role=radio` for segmented controls and the mode list, `aria-live=polite` on the status card, `role=alert` on the alert strip when it is a danger, `role=dialog` with `aria-modal` on sheets, `role=log` on the log tail, labelled inputs, `lang` follows the pack.
- Not done: screen reader testing, forced-colors mode, RTL (`meta.dir` is reserved), focus trap inside sheets (the sheet is modal visually but Tab can leave it; the real build needs `inert` on the rest or a small trap).

## Defaults for the owner's 10 questions (default, pending owner confirmation)

| # | Question | Default applied in the mockup |
|---|---|---|
| 1 | History in v1 | Hidden in v1; the slot exists in navigation and code ("M2 slot" switch) |
| 2 | kW display | "≈ kW" as secondary text next to the big A and the kWh |
| 3 | Pending resume | Status "Reprise dans 0:45" with a cancel action ("Annuler la reprise") |
| 4 | Language and theme storage | In the browser only |
| 5 | Language pack upload | Installer only |
| 6 | Fault codes | One text per controller fault code 0x04 to 0x11 (table below) |
| 7 | "Not set up" | The Charge card links to the first-run wizard |
| 8 | Browser targets | Safari 16+ and Chrome 105+ |
| 9 | Wording | "borne" and "courant maximal"; installer area also in French |
| 10 | Hostname | In the header, hidden under 480 px |

**Fault table (question 6).** Source: the controller's own `J1772EvseController.h` (read-only reference), states 0x04 to 0x11 (`EVSE_FAULT_STATE_BEGIN` to `END`). The API's `fault_state` is the decimal value. 0x0C and 0x0D are commented as reserved in that file and have no text (they fall back to "Unknown controller fault"). 0x11 is marked "SAMD only". The wording is mine, to be confirmed.

| Code | Source name | EN text |
|---|---|---|
| 4 (0x04) | state D, vent required | Vehicle state D: ventilation required |
| 5 | diode check failed | Diode check failed |
| 6 | GFCI fault | Ground-fault (GFCI) trip |
| 7 | no ground | Bad ground connection |
| 8 | stuck relay | Stuck relay |
| 9 | GFI self-test failed | GFI self-test failed |
| 10 (0x0A) | over temperature | Over-temperature shutdown |
| 11 (0x0B) | over current | Over-current shutdown |
| 14 (0x0E) | relay closure fault | Relay closure fault |
| 15 (0x0F) | PP shorted | Cable proximity (PP) pin shorted |
| 16 (0x10) | PP missing | Cable proximity (PP) resistor missing |
| 17 (0x11) | EEPROM failure | Controller EEPROM failure |

## Missing API data

Each item says which screen needs it and the exact fields. Items 1 to 4 are new in v2 and block the Wi-Fi flow; items 17 to 27 are new in v3 (telemetry and session limit). Shapes follow `api/openapi.yaml` conventions (snake_case, base units with suffix, lowercase enums, unknown enum value = null).

### New in v2

1. **Wi-Fi scan** (screens: first-run Wi-Fi step, Settings > Wi-Fi). Installer level (the PIN is claimed first in the wizard).
   - `POST /api/v1/installer/wifi/scan` `{}` starts a scan: 202 `{}`; 409 `scan_in_progress`; 503 `busy`.
   - `GET /api/v1/installer/wifi/networks` returns `{ state: "idle"|"scanning"|"done"|"failed", age_s: int|null, networks: [ { ssid: string (1..32), rssi_dbm: int, auth: "open"|"wpa2"|"wpa3"|"wpa_wpa2"|"other", channel: int (1..14) } ] }`.
   - At most 20 entries (RAM bound), one per SSID with the strongest signal, sorted by `rssi_dbm` descending, hidden networks (empty SSID) left out.
   - Open point: a scan while the station is connected can interrupt traffic for a few seconds (open question 3).
2. **Wi-Fi join with feedback** (screens: wizard "Connecting", "Done"; Settings > Wi-Fi). The current API applies the `system` record only at restart: after a restart on the AP the phone is cut off and never learns of a failure. The flow needs try-then-commit.
   - `POST /api/v1/installer/wifi/connect` `{ ssid: string (1..32), psk?: string (8..63; absent for an open network), hidden: bool }` returns 202. The access point stays up while the station tries.
   - `GET /api/v1/installer/wifi/status` returns `{ state: "idle"|"connecting"|"connected"|"failed", ssid: string|null, reason: "auth_failed"|"not_found"|"timeout"|"dhcp_failed"|null, ip: string|null, rssi_dbm: int|null, ap_shutdown_in_s: int|null }`.
   - On `connected` the SSID and PSK are persisted into the `system` record (same write rules as `PUT /installer/system`), on `failed` nothing is stored.
   - The "Done" screen also needs `GET /info` `hostname` (exists) and the mDNS name `<hostname>.local`.
3. **Network facts in `/info`** (screens: wizard header "Setup access point"; Settings > Wi-Fi "Current connection"; Developer). Add `network: { mode: "ap"|"sta"|"ap_sta", ap_ssid: string|null, sta_ssid: string|null, ip: string|null, rssi_dbm: int|null, channel: int|null, mdns_name: string|null }`. The Wi-Fi page shows SSID, "password set", IP and signal; none is in `/state` or `/info` today.
4. **`system` record concurrency and restart flag** (screens: Settings > Wi-Fi and Settings > System; alert strip "Restart required").
   - Both pages write `PUT /installer/system`, which replaces the whole record: two sessions or two pages can overwrite each other. Needs either partial update (omitted field = unchanged, as `wifi_psk` already does) or an optimistic-concurrency token (`system_rev` in GET and `If-Match` on PUT).
   - `GET /installer/system` needs `restart_required: bool`, so the "Restart required" strip survives a page reload (today only the PUT response carries it).
5. **Developer zone data** (screen: Settings > Developer; installer level).
   - `GET /api/v1/installer/debug` returns:
     - `uptime_s: int`;
     - `reset_reason: "power_on"|"software"|"panic"|"task_wdt"|"int_wdt"|"brownout"|"external"|"other"|null`;
     - `heap: { total_b, free_b, min_free_b, largest_block_b }`;
     - `tasks: [ { name: string (≤16), stack_min_free_b } ]` (at most 16);
     - `rapi: { controller_version: string|null, tx_frames, rx_frames, timeouts, bad_checksum, resyncs: int, last_rtt_ms: int|null }`;
     - `build: { firmware_version, git_commit: string (12 hex), git_dirty: bool, built_unix_s: int|null }`;
     - `boot: { slot: "ota_0"|"ota_1", image_size_b: int, ota_state: "valid"|"pending_verify"|"unknown"|null }`;
     - `storage: { used_b, total_b }`.
   - `GET /api/v1/installer/logs?since=<seq>` returns `{ next_seq: int, dropped: int, lines: [ { seq, uptime_ms: int, level: "error"|"warn"|"info"|"debug", target: string, msg: string } ] }` from a RAM ring buffer. Open point: its size, and a rule that no secret (PSK, PIN, token) can reach it.
   - Which fields the firmware can really provide depends on the runtime (esp-hal or ESP-IDF); `null` is allowed everywhere.
6. **`git_commit` in `/info`** (screens: About, language download). `Info.build` is a free string (≤48 chars). A separate `git_commit` (12 hex) is needed to build the GitHub URL for language packs and to show in About.
7. **Language packs** (screen: Settings > Preferences, later). `GET /api/v1/i18n` returns `[ { code, size_b, ui_commit } ]`; `PUT /api/v1/i18n/{code}` (installer, body ≤ 32 KB, validated server-side); `DELETE /api/v1/i18n/{code}`. Not M1 if downloads come later.
8. **M2+ settings (shapes only, for planning; no API in v1).**
   - MQTT: `{ enabled, host (≤64), port (u16), username (≤32), password (keep/set/clear like `wifi_psk`), base_topic (≤64), connected: bool, last_error: string|null }`.
   - Home Assistant: `{ discovery_enabled, discovery_prefix, device_name }`.
   - Load shedding: `{ source: "mqtt_meter"|"ha"|..., max_grid_current_ma, reserve_ma, reaction_delay_s, fallback_current_ma }`.
   - Solar: `{ source: "mqtt_feed"|..., start_surplus_w, stop_surplus_w, min_charge_time_s, min_current_ma }`.

### New in v3: telemetry and session limit

All shapes below are proposals in the conventions of `api/openapi.yaml` (snake_case, base units with suffix, lowercase enums, `null` when the data does not exist; the UI hides a tile when its field is `null` or absent). Controller values follow the `measurements` convention: `{ value, age_ms, stale }`. Values from an external source carry their **source** and an **age**, because the UI shows both on the tile. Milestone in brackets.

17. **Session elapsed time [M1]** (tile Session time; replaces item 9). `State.session_elapsed_s: int|null`: seconds since the vehicle was plugged in (J1772 state A to B), `null` when no vehicle is plugged in. The UI ticks it locally between updates and shows the start time ("since 10:19") only when `clock.state` is `synced`. Open: whether it counts from plug-in or from the first current (open question 2).
18. **Vehicle state [M1]** (tile Vehicle, status card). `State.vehicle: { j1772: "a"|"b"|"c"|"d"|null, age_ms, stale }`, from the controller's J1772 state (`$GS`; the sleeping and disabled values map to `b`). The UI derives the four labels from it and from `status.kind`: `a` = unplugged; `b` and `status.kind` = `connected` = plugged in; `b` and `status.kind` = `paused` = waiting; `c` = charging; `d` = ventilation required (shown as a fault by the existing fault table). `null` while the link is down.
19. **Controller temperatures [M1]** (tile Temperature, Status page). `State.temperatures: [ { probe: "ds3231"|"mcp9808"|"tmp007", ddegc: int, age_ms, stale } ]`, at most 3, only probes that are fitted. RAPI `$GP` returns three values and a sentinel for a missing probe; the firmware must filter the sentinel (an absent probe is omitted, never `0` or a large negative value). The existing `measurements.temperature_ddegc` can stay as "the hottest probe".
20. **Lifetime energy [M1]** (tile Lifetime energy). `measurements.lifetime_energy_wh: { value: int, age_ms, stale }|null`, from `$GU` (the controller's accumulated Wh). The tile says "Controller total": it is not a billing meter and the controller may reset it.
21. **Load shedding summary [M2]** (tile Load shedding, desktop Data sources card). `State.shedding: null | { active: bool, source: "mqtt"|"ha", house_power_w: int, limit_w: int, headroom_w: int, cap_ma: int|null, age_s: int, stale: bool }`. `null` when shedding is not configured. `cap_ma` is the current the shedding allows now (`null` when not active) and must equal the value in `limits` when shedding is the binding cap (add `shedding` to the `binding` enum; the mockup uses `limits.binding = shedding` and the sentence "Current limited by load shedding (10 A)").
22. **Solar summary [M2]** (tile Solar). `State.solar: null | { production_w: int|null, export_w: int|null, surplus_used_w: int|null, source: "mqtt", age_s: int, stale: bool }`. `null` when the solar feed is not configured; each number can be `null` when the feed does not provide it.
23. **External vehicle data [HA/MQTT]** (tiles Vehicle charge and Time remaining; precondition of the charge-level stop limit). `State.vehicle_external: null | { source: "ha"|"mqtt", soc_pct: int (0 to 100), target_soc_pct: int|null, eta_s: int|null, observed_unix_s: int|null, age_s: int, stale: bool }`. The value, the **source** and the **timestamp** all come from the external publisher; `age_s` is computed by Nova, so it stays right when the clock is unset (`observed_unix_s` is then `null`). `stale` follows the expiry per source of the existing "external data expires per source" rule (15 min is the mock value). `null` when there is no such data at all (the tile and the SOC limit then do not exist). No manufacturer API: the data only arrives through MQTT or the HA integration.
24. **Session stop limit, state [M1 for duration and energy, HA for charge level]** (status card strip, Time remaining tile, "Limit reached" state). `State.session_limit: null | { kind: "duration"|"energy"|"soc", target: int, progress: int, remaining_s: int|null, remaining_source: "nova"|"vehicle"|null, reached: bool, set_unix_s: int|null }`, with `target` and `progress` in seconds (duration), Wh (energy) or percent (soc). `remaining_source` is `nova` for duration, and for energy (energy left ÷ present power, `null` when the power is 0), `vehicle` for soc (the vehicle's own ETA, `null` if it gives none). The UI builds "1 h 12 left of 2 h" and the bar from `target`, `progress` and `remaining_s`.
25. **Session stop limit, commands [M1; soc needs item 23]** (Limit sheet, Stop tab).
    - `POST /api/v1/commands/session-limit` `{ kind: "duration"|"energy"|"soc", target: int }` replaces any active limit (one at a time). Errors: 422 `out_of_range` with the bounds in the params (proposed: duration 60 to 86400 s, energy 1000 to 100000 Wh, soc 20 to 100 %); 409 `soc_unavailable` when `kind` is `soc` and `vehicle_external` is absent or stale; 409 `no_session` when no vehicle is plugged in; 503 `busy` as for the other commands.
    - `POST /api/v1/commands/clear-session-limit` cancels it (idempotent).
    - Rules to specify in charge-control: duration counts **charging time** (current above 0) from `set_unix_s`, not wall time; energy counts from the moment it is applied; the limit is cleared on unplug (open question 6); reaching it closes a new permission gate `session_limit` (add to `closed_gates` and to `paused_by`), so it can only **lower** the current to 0 and never raises it, which keeps the min-combined and AND-ed rules; it is cleared by `clear-session-limit` or by a Resume command that says so (the existing `POST /api/v1/commands/resume` with a new optional `clear_session_limit: true`, which the "Resume without limit" button sends; a plain Resume while the limit is reached would stop again at once, so it must be refused with 409 `session_limit_reached`).
    - `paused_by` gains `session_limit`; the event stream gets `session_limit_reached` `{ kind, target }` so the UI can show the state at once.
26. **Charge-level limit and stale vehicle data [HA]** (not drawn). Needs a rule: when `vehicle_external` goes stale while a `soc` limit is active, the proposed behaviour is to keep charging, raise a warning `session_limit_unverifiable`, and let the vehicle stop at its own target (open question 4).
27. **Data-source status [M1 for controller, clock and Wi-Fi; M2 and HA for the rest]** (desktop Data sources card). `State.sources: { controller: { link, age_ms }, mqtt: { state: "disabled"|"connected"|"error"|null, age_s: int|null }, vehicle_data: { state: "none"|"fresh"|"stale", source: "ha"|"mqtt"|null, age_s: int|null } }`; the clock comes from `clock` and the Wi-Fi name and signal from `network` (item 3). Mostly derivable from the fields above; listed so the card does not invent a second source of truth.

### Still missing from v1

9. **Charge, session duration:** `State` has no elapsed or start time of the session; add `session_elapsed_s`. Specified in item 17 (v3), which replaces this item.
10. **`reset_stalled` warning:** raised by config D8, but missing from `StateWarning` and from `EventWarning` in `api/openapi.yaml`. The mockup shows it with an FR and an EN text.
11. **Pending resume (owner default 3):** `resume_in_ms` is non-null while a resume is pending, which is enough for the countdown. Not specified: the value of `paused_by` during the countdown (the mockup assumes `user_pause`), and that a `Pause` command during the countdown cancels the pending resume. Needs a scenario in charge-control and a sentence in the OpenAPI text.
12. **History tab:** no endpoint (M2+). Hidden in v1 (owner default 1).
13. **Login lockout on page load:** a lockout can only be discovered by attempting a login (429 `locked_out {retry_after_s}`).
14. **User settings:** the API has no user-level setting other than mode and limits; language and theme are browser-local (owner default 4).
15. **Temporary limit bounds:** the 6 A minimum and the 60 to 86400 s duration range exist only in error params and schema text, so the mockup hard-codes 6 A and presets from 30 min to 24 h.
16. **kW:** the UI computes `current × voltage`; if `voltage_mv` is the configured nominal value and not a measurement, "≈" is accurate but should be confirmed (open question 6).

## Open questions for the owner (new in v2)

1. **Wi-Fi join semantic:** try-then-commit with the access point kept up (needs AP and STA at once, my recommendation, gives failure feedback) or commit-then-restart (simpler, no feedback)?
2. **Wizard order:** PIN, Limits, then Wi-Fi last (it is the step that cuts the phone's connection). Confirm, or put Wi-Fi first?
3. **Scan while connected:** accept a short traffic interruption when scanning from Settings > Wi-Fi on a unit already on the home network, with a warning, or only allow scanning on the access point?
4. **Locked sections for non-installers:** show them with a lock (mockup) or hide them from the list?
5. **Developer zone:** log ring-buffer size and content rules (no secrets), and whether "Copy" should become a download. Also whether the zone ships in release builds or only in debug and beta builds.
6. **kW:** is `voltage_mv` measured or nominal on the target hardware (affects the wording of "≈ kW")?
7. **Fault wording:** confirm the table above, and whether the unknown-code fallback should show the raw code only.
8. **HA section:** keep a "maybe" page in the navigation for M2, or remove it until decided?
9. **M2 pages in the v1 build:** keep the previews (about 40 keys, small code) or drop them from v1 to save size and show M2 sections only as locked rows?

## Open questions for the owner (new in v3)

1. **Vehicle tile versus status title:** the tile (J1772 state) overlaps the title ("Charging") on purpose, as the owner asked for the vehicle connection status. Keep both, or drop the tile on phone when it says the same as the title?
2. **Session time:** count from plug-in (state B) or from the first current? Does it keep counting through a pause? (The mock counts from plug-in, through pauses.)
3. **Time remaining, which source wins:** when a Nova stop limit is active its own estimate is shown; otherwise the vehicle's ETA. If both exist and disagree, the mock shows the stop-limit one and the source is on the tile. OK?
4. **Charge-level limit with stale vehicle data:** keep charging with a warning (proposed, because stopping a charge on a lost network is a worse surprise), or stop?
5. **Duration limit:** charging time (proposed) or wall-clock time? Counted from when it is applied (proposed) or from plug-in?
6. **Lifetime of a stop limit:** cleared on unplug (proposed), or kept as a standing preference ("always stop at 80 %")? A default target would be a setting, not a session limit.
7. **Energy limit:** keep it with duration in M1 (recommended), or leave it out of v1?
8. **SOC tile when unplugged:** the mock hides it (vehicle data exists but the car is not here). Show the last known SOC instead, marked stale?
9. **Temperature and lifetime energy on the Charge screen:** they are the lowest priority and could live only in Settings, Status. Keep them as tiles?
10. **Narrow or short desktop windows** (900 to 1100 px wide, under 640 px high): guarantee no-scroll there too, or accept clipping in the worst alert cases?
11. **M1 minimal on desktop** shows two large tiles (and the data sources card on tall screens). Acceptable, or should the minimal level use a smaller grid with a visible "more data later" card?
