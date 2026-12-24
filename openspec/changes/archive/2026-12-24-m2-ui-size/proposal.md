## Why

The UI has only 326 B free under its 102,400 B gzip ceiling at fa95c86d. Reserve space for future screens and make the cost of each PR visible.

## What Changes

- Minify and pack component styles together with short scoped names.
- Share repeated form styles, markup and locale-aware formatting where beneficial.
- Report the embedded size delta on PRs.

## Capabilities

### New Capabilities

### Modified Capabilities

- `web-ui` adds packaging and size feedback requirements.

## Impact

Web build, generated assets, api host tests and CI. Keep the console and both dictionaries embedded. No API or controller changes.
