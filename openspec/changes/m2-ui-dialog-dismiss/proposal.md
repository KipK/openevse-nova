## Why

Owner, 2026-12-25: on a desktop, a click outside a window such as Boost should close it. Today only its Close button and Escape do.

## What Changes

- A click on the dimmed page around a window closes it, like its Close button: limit, Boost, help, charge details, warnings, installation on an iPhone. They share one component.
- The two specs that give the size limit of the UI say 118,784 B, the limit agreed by the owner on 2026-12-24 and built since `m2-schedule-boost`, whose deltas had left them at 110,592 B. Text only.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: how the windows close; the size limit.
- `http-server`: the size limit.

## Impact

`web-ui` (`ChargeDialog.svelte`) and the committed assets. The firmware update question and the full-screen console keep their own buttons.
