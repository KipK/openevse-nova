# Proposal: m2-online-help

## Why

The settings pages explain MQTT topics, signs, limits and delays to people who are not technicians. These descriptions make the pages hard to read on a phone. The owner's idea (approved 2026-12-23): "?" buttons that open a small window whose text is a file of the GitHub repository.

## What Changes

- **A "?" button** beside 13 settings of the Measurements, MQTT and Load shedding pages. It opens a small window with a short help text and a link to the section of the full guide.
- **Help texts in `docs/help/<language>/<topic>.md`**, one file per topic and language, in English and French from the start. A missing translation falls back to English.
- **Text only:** paragraphs, bold and lists. Nothing in a file can run, or change the page that commands the charger.
- **Own version.** A published firmware reads the help of its own version, any other build reads `main`.
- **Short pages.** The long descriptions move behind the "?". Each field keeps at most one short line: what to know to type the right thing without Internet.
- **"W or VA".** The labels and lines of the power fields say so, because some meters give VA. Displayed values stay in W, and the help explains why 1 VA counts as 1 W.
- **No Internet:** the window says so. Live values, warnings, refusals and notices stay whole in the page.
- **An automatic check** refuses a "?" without its English or French file, a file that the window cannot show, and a guide link to a missing section.
- **Release builds say which help they read**, so that a missing version tag is seen before publishing.
- The rule "no request to another origin" gets this one exception, on a click only.

## Out of scope

- Help on other pages. `m2-solar-divert` adds its own topics with the same button.
- Translated guides: they stay in English, and the link says so.
- Offline help, search, images, videos.
- Help during the first setup, where there is no Internet.
- Language packs, not blocked.
- A release workflow.

## Safety impact

No current, RAPI, authorization, energy or storage path is touched. Two risks remain. A shorter line could let someone type a dangerous value: the lines keep the units, the direction, "car included" and the right voltage, and a test holds them. A downloaded text could give bad advice or carry code: it is shown as text only, and comes from the repository that also publishes the firmware.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: help windows, their source and version, one short line per field, the exception to the rule on other origins and on the request queue.

## Impact

`web-ui`, `docs/`, `tools/check.sh`, one small workflow for `docs/`, `firmware/esp32/build.rs` and `build.sh` (version tag). No change to the crates, the firmware sources, the API or the Content-Security-Policy. No new dependency. Coding needs the owner's go-ahead, after `m2-measurements-page` is archived.
