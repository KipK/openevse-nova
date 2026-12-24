## Context

`m1-api-v1` D9 kept the token in page memory because every allowed host name is an origin of the UI, so storage could be read by a page served under a poisoned name. The owner accepts that risk for the tab alone, to stop the PIN prompt after each reload (2026-12-23, asked with the risk stated).

| # | Fact | Source |
|---|---|---|
| F1 | A session ends after 600 s idle or 3600 s in all; at most 2 exist; a restart ends all | `crates/api/src/session.rs` |
| F2 | Every reload followed by a login opened one more session, and could revoke the one of another device | F1 |
| F3 | `sessionStorage` belongs to one tab and one origin. A reload keeps it. A duplicated tab, a window with an opener and a closed tab that the browser reopens get a copy | HTML standard; browsers |
| F4 | Any installer 401 already drops the token and shows the login with "Session ended" | `api.ts`, `installer.svelte.ts` |
| F5 | The UI cannot be framed (`frame-ancestors 'none'`), and its only link to another site has `noopener` | `m1-api-v1` D9, `Help.svelte` |

## Goals / Non-Goals

A reload keeps the session. Not a goal: staying logged in after the tab is closed, or for longer than Nova allows.

## Decisions

- **D1. `sessionStorage`, key `nova.session`, through `prefs.ts` only.** The lint allows that key in that storage and nothing else. Rejected: `localStorage` (shared by all tabs, survives the browser); a cookie (sent by itself, so it opens CSRF, and a proxy sees it).
- **D2. The page trusts the kept token until Nova refuses it.** No extra request at load. The first snapshot of a claimed unit keeps it; `unclaimed` or `recovery_required` drops it. A token that is too old gets a 401 at the first installer request, exactly as in a page left open. The firmware page sends none before the upload, and a browser can lose the 401 of an upload, so the upload first reads `installer/limits`.
- **D3. The stored text is checked against the token format** before it is used in a header.
- **D4. Dropped when the page learns that the session ended**: Lock (from the tab at once, before its request leaves the queue), a PIN change, any installer 401, an erased unit. When the storage refuses, the session works until the reload, as before.

- **D5. One padlock, in the header.** An open padlock (44 px target, name "Lock") beside the connection state, only while the session is open. It replaces the button of the Installer page: one place, the same everywhere. Not shown in the first setup, where the session is needed to go on, nor during an upload. It works without a connection too: the tab forgets the token. Edits not saved are dropped, as when leaving the page. Disabled while a login, a PIN change or a factory reset is under way. When Nova does not confirm the logout, the notice is on the login form, so it is not seen from the Charging or Status page: the tab is locked all the same.

- **D6. The Wi-Fi step can be skipped.** On a unit with no stored network the open session leads to that step, which had no way out but a reload. A reload now keeps the session, so the page would have been held there, without Pause or Off. "Skip this step" opens the normal pages for this page load.

## Failure modes

| Case | Result |
|---|---|
| Nova restarted, or the session ended, before the reload | The page looks unlocked, the first request gets 401, the login is shown |
| Lock while another request is under way, then a reload | The logout may never leave, but the tab no longer holds the token. Nova's session ends within 10 minutes |
| Firmware upload with a session that ended | The read before it gets 401: login, no upload |
| Lock while another copy of the tab is open | The other copy gets 401 at its next request |
| Lock without an answer from Nova | The token is gone from the tab; Nova's session ends within 10 minutes |
| Another charger takes the address | The token is unknown there: 401 |

## Risks / Trade-offs

- Someone who takes the unlocked phone and reloads stays installer, for 10 minutes without use and one hour at most. Without the reload they already could. "Lock" ends it at once.
- A closed tab that the browser reopens ("reopen closed tab", session restore) can get the token back, within the same limits. Closing the tab used to end the access on that device for sure; "Lock" still does.
- A page served under a poisoned name can read the token if it opens in the same tab, or in a window that it opened from there, while the session lives. It could already capture a PIN typed into it. A factory reset, a PIN change and a firmware upload still ask for the PIN.

No RAPI, current or energy path changes.
