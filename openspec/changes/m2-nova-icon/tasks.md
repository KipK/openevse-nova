# Tasks

Levels: [L1] host and local browsers, [L3] real phone (owner only; agents never tick it). No L2 task: the firmware sources do not change, and the server already serves whatever `ui/` holds. The probes are done (design F14 to F18).

## 1. Page and icon (`web-ui-dev`)

- [ ] 1.1 `web-ui/index.html` and `web-ui/public/apple-touch-icon.png` as in the design, section "The page"; in `main.ts`, remove `#boot` right after `mount()` (D5). Verify: `npm run build` writes four files
- [ ] 1.2 Add `apple-touch-icon.png` to the exact file list in `web-ui/scripts/size.mjs`, `tools/check.sh` and `.github/workflows/ci.yml`; correct `web-ui/README.md` and the comment of `vite.config.ts`. Verify: "Unexpected file in the build": `node scripts/size.mjs` fails with one extra file in `ui/`
- [ ] 1.3 Size with the gate, `cargo test -p api --test ui_budget -- --nocapture`: about 100,270 B of 102,400 B, recorded in F17; `firmware/esp32/build.sh release esp32` passes its gate [L1]

## 2. Tests and review

- [ ] 2.1 Browser tests in the three engines, under the real policy, with a delayed, missing or failing `app.js`: "Fast load", "Slow load" (centred in both themes, ring around the centre of the N), "Unreachable charger after the page loaded", "Reduced motion while loading", "Script missing" (accessible text, link at least 44 px high, reload keeps `?portal`), "Script that fails at start", "Browser without JavaScript"; INV1 to INV3. Use Playwright's clock or a shorter delay set by the test, not a wait of 15 s per case, if it is reliable for CSS; else one 15 s case per engine [L1]
- [ ] 2.2 "Icon in the browser tab" (one icon link, a data address, no icon request) and "Icon file for iPhones": the PNG is 180 by 180, opaque, and matches the SVG of the tab drawn on a canvas, corners excepted. The path in `index.html` is the same in the link and in the loader. The four colours equal `--bg` and `--ink` of `tokens.css` [L1]
- [ ] 2.3 Code review by a read-only `web-ui-dev`: INV1 to INV3, no other change to the page. Verify: findings fixed

## 3. Owner

- [ ] 3.1 On an Android phone, with the test charger, in Chrome: the N in the tab list; menu, "Add to Home screen": the N on the home screen, sharp, and it opens the page. Then reload the page far from the Wi-Fi access point: N and ring in the centre, no unpleasant flash on a normal load. If the home-screen icon is wrong, apply the fallback of D1 and check again [L3]

## Workflow follow-up

- Archive after `m2-online-help`, with `README.md`: tick the line "Nova icon", correct the UI size.
- `m2-solar-divert`: its delta on the size requirement takes the wording of this one, with 110,592 B.
- `v1-real-charger-validation`, group 5 (pre-release users): add one item, "add the page to an iPhone's home screen: the N is shown" (R2).
