# Tasks

Levels: [L1] host and local browsers, [L2] esp-emu, [L3] real phone and charger (owner only; agents never tick them). Tests are named after their scenario. The probes that the design rests on are done (F11 to F18), except the phone: task 1.5 is that probe and comes before group 2.

## 0. Before any code

- [x] 0.1 Design review by a fresh `architect`: D1, D2, D5, the MODIFIED requirements against `m2-nova-icon` and `m2-solar-divert`. Verify: findings folded, `openspec validate m2-installable-app --strict`. Done 2026-12-23: no high finding, nine others folded (test oracles, the icon requirement, expired login with an open stream, cookie room, Origin, no change in `build.rs`)

## 1. Manifest, icon and login cookie (`web-ui-dev`)

- [x] 1.1 `public/manifest.webmanifest` (D1) and `public/icon-512.png` (from the design); the link added by `app.js` over https only. Verify in the DOM: no `link[rel=manifest]` over http (INV1), exactly one over https with `use-credentials`; then `Page.getAppManifest` (CDP) against a fake https host that refuses requests without its cookie. A test browser does not request the manifest by itself and reports no installability error: "installable" is proved by 1.5, or by hand in 3.1 [L1]
- [x] 1.2 The two new names in the exact lists of `web-ui/scripts/size.mjs`, `tools/check.sh` and `.github/workflows/ci.yml`; `web-ui/README.md` and the comment of `vite.config.ts`. Verify: "Unexpected file in the build"; `firmware/esp32/build.sh release esp32` passes its gate [L1]
- [x] 1.3 `credentials: 'same-origin'` in `api.ts`, with the reason in a comment. The fake API records `credentials` for Nova too, and the test named "no cookie" is renamed. Verify: "Command through a login proxy" (the cookie is on the request, in a browser), "Token stays out of cookies" (INV3); the help request still says `omit` [L1]
- [x] 1.4 "Icon cropped to a circle" (INV4): 512 by 512, opaque, same drawing as the tab icon, letter inside the circle. An https page opens only `wss://` on its own host and calls no http address (INV2) [L1]
- [x] 1.5 **Owner, phone probe, before group 2.** Install this image on the test charger, remove the Nova app or shortcut now on the phone, open the charger's https address in Chrome (not incognito), menu, install. Pass: no Chrome badge on the icon, no bar, live values, a mode change is confirmed. If the badge or the bar is still there: note what `chrome://webapks` shows for Nova, stop, back to the `architect` (R1) [L3]. Passed 2026-12-23, owner, image f3e07c75: no badge, no bar, live values, everything OK

## 2. Button, reload, help and guide (`web-ui-dev`)

- [x] 2.1 The button of D3 and its texts in both languages. Verify: "Android offers the installation", "Already installed", "iPhone over https", "Settings over http", "Computer over https"; 44 px target, both themes, 360x640, axe finds nothing [L1]
- [x] 2.2 "Reload the page" in the lost-connection strip (refused stream included) and beside a command that failed without an answer from Nova (D5), https only, styled like the other buttons. An expired login must not read as "The installer session has ended". Verify: "Login expired", "Login expired while the stream stays open", "Connection lost over http"; no reload by itself [L1]
- [x] 2.3 `docs/https-access.md` (D6): short, with examples, the nginx example, Android and iPhone steps, what to do when something looks wrong (403, commands refused, update refused). Verify: `node web-ui/scripts/help.mjs`
- [x] 2.4 Topic `extra_host_names` in English and French, its "?" in `InstallerSystem.svelte`. The warning about names that one does not control stays in the page. Verify: "Help for a proxy", the check of the help texts, unsaved edit kept [L1]
- [x] 2.5 Size with the gate: `cargo test -p api --test ui_budget -- --nocapture`. Verify: at most 102,400 B, figure recorded in F22; over it, the icon in two colours (D8) [L1]

## 3. Checks

- [x] 3.1 `esp-firmware-dev`: the nginx example of the guide, copied as it is, in front of an L2 unit (`tests/l2/hold_unit.py`, the name stored through the API, then a restart). Verify: page, `wss` for 2 min, installer login, a settings save, a firmware upload after which the page goes live again by itself; the manifest served with its type; with Chromium, the largest cookie that still lets a save with a body of 1,024 B pass when the proxy does pass cookies on, written in the guide. By hand, nothing added to CI [L2]
- [x] 3.2 One code review of groups 1 and 2 by a read-only `web-ui-dev`: INV1 to INV4, texts read as a non-technician in both languages, the guide says all eight conditions of D6. Verify: findings fixed. 2026-12-23: no high finding, six medium and low ones fixed; the reload button now also stands beside a failed installer login

## 4. Owner

- [x] 4.1 Final check on the Android phone, once the app of 1.5 is removed. **Needs:** the https proxy already in place in front of the test charger, a valid certificate, its name in "Extra host names", an image with groups 1 and 2. Nobody but the owner touches the proxy. Pass: Passed 2026-12-23, owner, image fa95c86d: "everything OK", colours perfect, button and its hiding OK, help and guide OK
  - Settings shows "Installer sur mon téléphone" in Chrome; pressing it installs Nova;
  - no Chrome badge, no bar, live values; the button is gone in the app;
  - the icon is sharp, and the colours at the top and at the opening suit in the light and dark themes (D1);
  - a mode change and an installer save work;
  - the charger restarted from Nova: the app goes live again by itself;
  - a "?" then its guide, and back to the app;
  - over plain http, Settings says nothing about installing [L3]
- [x] 4.2 If the proxy has a login page: let it expire or log out, open the app again, log in. Pass: "Recharger la page" or a new start leads to the login, then to Nova. Otherwise note "not applicable" [L3]. Passed 2026-12-23, owner, with the login of their proxy: a reload does not ask for the password while logged in, and asks for it after a new connection

## Workflow follow-up

- Archive after `m2-nova-icon`, whose wording of the size requirement this one contains. Tick the line in `README.md`, add the guide to `docs/`, correct the UI size.
- `m2-solar-divert`: its deltas on the size requirement (110,592 B) and on "Help opens in a small window on request" take the wording of this one: "Unexpected file in the build", the `http://` in "Design tokens add no asset", "Help for a proxy" and the extra host names are missing there today.
- `v1-real-charger-validation`, group 5: one item, "over https, on an iPhone: the button's sentence matches the menu, and the app opens without Safari's bars" (R2).
