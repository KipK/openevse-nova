## Why

Owner, 2026-12-25: on a desktop, a click outside a window such as Boost should close it. Today only its Close button and Escape do.

## What Changes

- A click on the dimmed page around a window closes it, like its Close button: limit, Boost, help, charge details, warnings, installation on an iPhone. They share one component.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: how the windows close.

## Impact

`web-ui` (`ChargeDialog.svelte`) and the committed assets. The firmware update question and the full-screen console keep their own buttons.
