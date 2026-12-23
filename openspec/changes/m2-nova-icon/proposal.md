# Proposal: m2-nova-icon

## Why

The browser tab shows an empty icon, a page added to the phone's home screen gets an icon made up by the phone, and the page stays blank until its script runs. The owner asked for the "N" of the page header in the three places (2026-12-23).

## What Changes

- **Browser tab:** the N, dark on a lime rounded square, written inside `index.html`. No extra request.
- **Home screen:** Android uses the same drawing. iPhones look for a picture at a fixed address, `/apple-touch-icon.png` (364 B), so Nova serves one.
- **While the page loads:** the N in the centre with a thin ring turning around it, after half a second, so that a normal load shows nothing extra. The ring stands still when the system asks for reduced motion.
- **If the page never starts:** after 15 s the ring stops, and one sentence in English and French says to check the Wi-Fi, with a "Reload" link. Today the page stays blank.

The letter is a drawing, not text: it looks the same on every device.

## Out of scope

- An installable app (own window, offline use): browsers require https for it. Nothing here blocks it after TLS.
- A manifest, `favicon.ico`, other icon sizes, a percentage.
- The N of the page header, which stays as it is.

## Safety impact

None. No current, RAPI, authorization, storage or API path is touched. The loading screen goes away before any state is shown, so it cannot hide a fault.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: the icon, the loading screen, and the wording of the size requirement, which now names the small files that phones ask for.

## Impact

`web-ui` (`index.html`, one line of `main.ts`, one picture), and the three checks of the exact file list. No change to the crates, the firmware sources, the HTTP server or the Content-Security-Policy. No new dependency. Size: +1,210 B, 100,270 B of the 102,400 B budget.
