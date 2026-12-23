# Tasks

Levels: [L1] host and local browsers, [L3] real phone (owner only; agents never tick it). No L2 task: the firmware sources do not change, and the server already serves whatever `ui/` holds. The probes are done (design F14 to F18).

## 1. Page and icon (`web-ui-dev`)

- [x] 1.1 `web-ui/index.html` and `web-ui/public/apple-touch-icon.png` as in the design, section "The page"; in `main.ts`, remove `#boot` right after `mount()` (D5). Verify: `npm run build` writes four files
- [x] 1.2 Add `apple-touch-icon.png` to the exact file list in `web-ui/scripts/size.mjs`, `tools/check.sh` and `.github/workflows/ci.yml`; correct `web-ui/README.md` and the comment of `vite.config.ts`. Verify: "Unexpected file in the build": `node scripts/size.mjs` fails with one extra file in `ui/`
- [x] 1.3 Size with the gate, `cargo test -p api --test ui_budget -- --nocapture`: 100,072 B of 102,400 B, recorded in F17 (done); `firmware/esp32/build.sh release esp32` passes its gate: 1,253,472 B (6edf40e) [L1]

## 2. Tests and review

- [x] 2.1 `e2e/boot.spec.ts`, three engines, real policy, `app.js` held, missing or failing: "Fast load", "Slow load" (N at once, ring after 0.5 s, centred, both themes), "Unreachable charger", "Reduced motion", "Script missing or failing", "Browser without JavaScript"; INV1, INV3. CSS times are set through `getAnimations()`, no wait. The 15 s scenarios went (owner, 2026-12-23) [L1]
- [x] 2.2 "Icon in the browser tab" (one icon link, a data address, no icon request) and "Icon file for iPhones": the PNG is 180 by 180, opaque, and matches the SVG of the tab drawn on a canvas, corners excepted. The path in `index.html` is the same in the link and in the loader. The four colours equal `--bg` and `--ink` of `tokens.css` [L1]
- [x] 2.3 Read-only code review: INV1 and INV3, no other change to the page. 2026-12-23, done by the coordinating session, which did not write the code: no finding

## 3. Owner

- [x] 3.1 On an Android phone, with the test charger, in Chrome: the N in the tab list; menu, "Add to Home screen": the N on the home screen, sharp, and it opens the page. Then reload the page far from the Wi-Fi access point: N in the centre at once, then the ring, no unpleasant flash on a normal load. If the home-screen icon is wrong, apply the fallback of D1 and check again [L3]. Owner, 2026-12-23, test charger: icon and loading screen OK (6edf40e); on the home screen, the N without a browser badge once installed as the app of `m2-installable-app` (f3e07c75, fa95c86d). The fallback of D1 was not needed

## Workflow follow-up

- Archive after `m2-online-help`, with `README.md`: tick the line "Nova icon", correct the UI size.
- `m2-solar-divert`: its delta on the size requirement takes the wording of this one, with 110,592 B.
- `v1-real-charger-validation`, group 5 (pre-release users): add one item, "add the page to an iPhone's home screen: the N is shown" (R2).
