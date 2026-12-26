## Why

During a firmware update the progress bar goes to 100 % at once and stays there until the charger restarts (owner, on the test charger, 2026-12-26). The page shows what the browser reports for the upload (`XMLHttpRequest.upload.onprogress`), which counts the bytes handed to the operating system. A PC buffers the whole 1.3 MB image in one go, so the figure says nothing about what the charger has received and written.

## What Changes

- The bar shows what the charger has received: `firmware_update.received_bytes` over `total_bytes`, which the state document already carries during an update ("Update progress is visible to every client").
- The page reads the state about once a second during the upload, by a plain request: its event stream stays closed, as today. The firmware keeps connections for such requests during an update, on the access point too.
- The browser's own count is no longer used.
- No change to the firmware or the API.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: a new requirement says where the progress of an update comes from, and "One HTTP request at a time" names these reads as an exception.

## Impact

- `web-ui/src/lib/firmware.svelte.ts`, `web-ui/src/lib/api.ts`, their tests, and the built UI in `firmware/esp32/ui/`.
- Up to one short request a second during an update. A failed or slow one changes nothing but the bar.
- Not touched: the upload itself, its retry, its refusals, the safety path.
