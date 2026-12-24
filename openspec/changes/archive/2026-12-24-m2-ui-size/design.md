## Context

The web-ui build injects per-component CSS. The api host budget test shares ui_pack.rs with firmware.

## Goals / Non-Goals

Recover at least 3,000 B relative to fa95c86d without changing the user interface. Keep offline operation and the existing file set. No translation delivery or console changes.

## Decisions

1. Extract CSS in production, minify with Vite and inline one stylesheet in app.js with the existing CSP. Assign short scopes by deterministic sorted relative paths. Refuse missing scopes or unexpected output. Preserve development hot reload.
2. Share identical styles, form elements and derived formatters where semantics and size allow. Keep validation and command paths intact.
3. Compare committed resources using the same Rust gzip routine for both revisions. Publish totals, signed delta and headroom in the PR job summary. Keep the existing hard gate independent. Use only base assets as data.

## Risks / Trade-offs

Styles become eager. Check cascade, dialogs, themes and mobile layout in Chromium. A missing baseline must be explicit. No changes to stale data, communications loss or reboot handling.
