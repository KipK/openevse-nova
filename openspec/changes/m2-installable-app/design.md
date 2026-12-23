# Design: m2-installable-app

Not on the safety path: page, static files and guides. No `safety-reviewer`. Crates touched: none.

## Facts

Read or measured 2026-12-23. "Chromium" is the source of 159.0.8154.112, the version of the owner's phone (`components/webapps/browser/` unless said otherwise). "Prototype" is a throwaway build of D1 to D5, deleted. "Proxy run" is nginx with TLS in front of the real `test esp32s3` image (7b2b5b5) in esp-emu, driven by Chromium and curl [L2].

| # | Fact | Evidence |
|---|---|---|
| F1 | Without a manifest, a page at the root of its host still installs, as a "DIY" app whose display is `minimal-ui`: a window with a bar | Chromium, `android/add_to_homescreen_data_fetcher.cc` (`kNoManifestAtRootScope`, `UpdateDisplayMode(webapk_compatible)`), `android/shortcut_info.cc:160`, `:310`; `add_to_homescreen_params.cc:53` |
| F2 | The owner's phone shows that bar, and a Chrome badge on the icon | owner, Android 17, Chrome 159, image 6edf40e behind their proxy [L3] |
| F3 | The badge is **not** explained by F1 alone. When Chrome cannot create the app package, it adds a shortcut with the same display instead. A badge fits such a shortcut | `chrome/browser/android/webapk/webapk_install_service.cc:147`. That this happened on the phone, and that the launcher draws the badge: **unverified**, task 1.5 |
| F4 | A manifest with a name, `start_url`, `display: standalone` and a PNG icon of at least 144 px is a full app; `standalone` is kept | Chromium, `installable/installable_evaluator.cc:35`, `:219`; `shortcut_info.cc:179`. The probe page, with 192 and 512 px icons, had neither bar nor badge [L3, owner] |
| F5 | Chrome sends the manifest, the address and the picture to a Google server that builds the package. The server does not have to reach the charger | `webapk_proto_builder.cc:112` (`image_data`); `android/webapps_utils.cc:33` |
| F6 | On Android, Chrome wants 83 dp for a maskable icon (218 to 332 px on current phones, minimum 83 px) and 48 dp for a plain one. A 180 px picture is accepted but enlarged | `installable/installable_icon_fetcher.cc:59-90`, `android/java/res/values/dimens.xml` |
| F7 | A maskable icon may be cropped to a circle of 40 % radius. In the 30-unit drawing that is 12 units; the corners of the N are at 9.9 | W3C manifest, "safe zone"; computed |
| F8 | `beforeinstallprompt` is not sent for an app already installed | web.dev, "install criteria"; `banners/app_banner_manager.cc:489-499`. web.dev also asks for 30 s on the page; the prototype got the event within 6 s without a tap [L1]. On a phone: **unverified** |
| F9 | An incognito tab cannot install. The certificate must be valid | `installable_evaluator.cc`, `CheckEligibility`, `IsContentSecure` |
| F10 | `theme_color` colours the status bar of the app, `background_color` its opening screen. A `meta theme-color` would replace the first | MDN, manifest `theme_color` |
| F11 | The current page works through a proxy that asks for nothing: page, state, `wss` for 70 s without a cut, installer password, a firmware upload of 1,310,528 B (202, then Nova restarted and answered again), all from the page; a settings PUT with the https origin, by curl | proxy run [L2] |
| F12 | Behind a login by cookie, the current page shows live values, but `GET /api/v1/state` is refused: `fetch` uses `credentials: 'omit'`, while the WebSocket carries the cookie. Every command goes through the same call | `web-ui/src/lib/api.ts:305`; prototype against a cookie login [L1] |
| F13 | With `credentials: 'same-origin'` the state, the manifest, its icon and the stream all pass the login | prototype [L1] |
| F14 | A name missing from "Extra host names", or a proxy that does not keep Host: 403 `origin_rejected` on everything, the page included | proxy run [L2]; `crates/api/src/guard.rs:74` |
| F15 | nginx refuses bodies over 1 MB by default. A firmware is larger: 413, and the page says "Connection reset or unexpected reply" | proxy run [L2]; nginx, `client_max_body_size` |
| F16 | Nova reads a request in 2,048 B, headers and body together, and a body may take 1,024 B. With curl, a cookie of 1,600 B passed and one of 2,000 B gave 400. A PUT from an emulated Android has 728 B of headers without cookie: about 296 B are left for the cookie and the proxy's own headers beside the largest body | proxy run [L2]; `firmware/esp32/src/http.rs` (`HTTP_BUFFER`, `read_body`); design review, measured [L1] |
| F17 | A proxy login of the "browser window" kind (HTTP Basic) uses the `Authorization` header, which Nova's installer session needs | `api.ts` (`Bearer`); not tried |
| F18 | When the login has expired, the stream is refused and the page says the connection is lost, for ever: nothing in the page leads to the login | prototype [L1] |
| F19 | An address outside `scope` opens inside the app with the browser's controls on top | MDN, manifest `scope` |
| F20 | `build.rs` embeds every file of `ui/` and gives `webmanifest` the type `application/json` | `firmware/esp32/build.rs:103-117` |
| F21 | The policy has no `default-src` and no `manifest-src`: a manifest is allowed | `crates/api/src/ui.rs`; prototype, no installability error [L1] |
| F22 | Size with the gate's compressor: 100,072 B today, **101,654 B** with the prototype (page and texts 534 B, manifest 191 B, icon 857 B). Group 1 as coded, link colours included: 101,229 B. Groups 1 and 2 as coded: **101,929 B** (D8 not needed); with the ages that tick every second (a fix of its own) and the review fixes: 102,074 B, 326 B under the gate | the gate's code on the builds [L1] |
| F23 | The nginx example of the guide works as written, only the charger's address changed: 403 `origin_rejected` before the name is stored, then page, `wss` open for 123 s (longest gap 1.55 s), installer login, save, and an upload of 1,313,680 B (202 after 36 s) after which the page goes live by itself. nginx keeps the whole file first, so the page shows 100% meanwhile | task 3.1, 2026-12-23, `test esp32s3` of 37e0c716 in esp-emu, nginx 1.31.11, Chromium 160 [L2] |
| F24 | Chromium finds the page installable there and sends `beforeinstallprompt`. Manifest served as `application/json`, icon as `image/png` | same run [L2] |
| F25 | With cookies passed on and a body of 1,024 B, the largest cookie is 335 B from a computer and 313 B from an emulated Android phone; one byte more gives 413 `body_too_large`. From about 1.4 kB the page itself is refused with 400 | same run [L2]. A real phone sends more headers, so less: unverified |
| F26 | nginx checks the login only when the stream opens: after it expired, the stream stayed open and live for the 75 s of the test, a pause got a redirect and was not applied, and "Reload the page" led to the login, then to Nova | same run, `auth_request` [L2] |

## Decisions

### D1. The manifest

`web-ui/public/manifest.webmanifest`:

```json
{"id":"/","name":"OpenEVSE Nova","short_name":"Nova","start_url":"/","scope":"/","display":"standalone","background_color":"#f5f4f0","theme_color":"#c9f36a","icons":[{"src":"/icon-512.png","sizes":"512x512","type":"image/png","purpose":"any maskable"}]}
```

It removes the bar (F1, F4). `app.js` adds `<link rel="manifest" crossorigin="use-credentials">` when `location.protocol` is `https:`. On http it would bring nothing and cost a connection. `use-credentials` lets the request pass a login (F13). The type stays `application/json` (F20): Chromium reads the manifest with it, and no firmware source changes.

**Colours.** Lime for the status bar, the same in both themes, like the icon and the header's N. The opening screen is the light page colour, as in the probe that the owner accepted. A manifest has one set of colours: in the dark theme the opening screen stays light for a moment. If the owner dislikes it (task 4.1), only these two values change.

### D2. One 512 px icon

The 180 px picture would be enough to install (F4, F6), but it would be enlarged on most phones and on the opening screen. The probe that worked had 512 px. One file does for all uses: `maskable` lets the launcher crop it to its own shape without a white frame, and the N stays whole (F7). Same drawing as `/apple-touch-icon.png`, full square, four colours. `apple-touch-icon.png` stays for iPhones.

Rejected: an SVG icon, never seen working on this path; 192 and 512 px together, one more file for nothing.

### D3. The button

In Settings, under language and theme. It exists only over https, on a phone, outside the installed app:

| Where | Shown | Action |
|---|---|---|
| Android | while the page holds a `beforeinstallprompt` | `prompt()`, once; the button then goes |
| iPhone, iPad | always | a small window with one sentence |
| Computer | never; the browser has its own command | none |
| Installed app, plain http, setup access point | never | none |

Chrome does not send the event for an app already installed (F8), so the button hides itself, with nothing to store. If the event never comes, there is no button and the guide names the browser's menu. An iPad that calls itself a Mac is recognised by its touch screen.

| Key | English | French |
|---|---|---|
| `install.button` | Install on my phone | Installer sur mon téléphone |
| `install.apple` | In the Share menu, tap "Add to Home Screen". | Dans le menu Partager, touchez « Sur l'écran d'accueil ». |
| `install.reload` | Reload the page | Recharger la page |

### D4. A plain http page shows nothing

A line such as "needs https" would send most users, who have no proxy, to a dead end. Someone who sets up a proxy must fill in "Extra host names" anyway: that is where the "?" goes (D6). It is also what the owner asked: offered only over https.

### D5. Behind a login

- `api.ts` uses `credentials: 'same-origin'` (F12, F13). Nova sets no cookie and reads none; its token stays in memory and in the header. The help texts from GitHub keep `omit`.
- Over https, the lost-connection strip gets a "Reload the page" button (F18), a refused stream included. The same button stands beside a command that failed without an answer from Nova, because the login can expire while the stream stays open. The page cannot tell an expired login from a charger that is off, so it does not reload by itself: that could replace its last values with an error page.

What the user then sees in the installed app:

| Event | Result |
|---|---|
| Charger restarts or is updated | As in the browser: greyed values, then live again; the page reloads itself for a new build. Through a proxy: F23; on a phone: task 4.1 |
| Login expired, stream cut | Connection lost. "Reload the page" shows the login |
| Login expired, stream still open (a proxy checks the login only when the stream opens, F26) | Values stay live, commands fail. "Reload the page" beside the failed command shows the login |
| Login expired, app opened from its icon | The login page. If it is on another host, the browser's controls show until it returns (F19) |
| "Full guide" of a help window | Opens apart from the app; closing it returns to Nova, as today. On a phone: task 4.1 |
| Charger off when the app opens | The proxy's error page |
| Phone without a network | Chrome's own page. No service worker, out of scope |

### D6. Guide and help

`docs/https-access.md`, for non-technicians first, then for whoever runs the proxy. Topic `extra_host_names` in both languages, with the "?" beside that field. The conditions, each with its reason above:

1. A valid certificate for the name (F9).
2. A host name of its own, with Nova at the root: `https://nova.example.org/`, never `https://example.org/nova/`.
3. The name typed in "Extra host names", then Nova restarted (F14).
4. Host and Origin kept as the browser sent them (F14). Nova accepts a request without Origin (`crates/api/src/guard.rs:83`), so a proxy that removes it removes that check.
5. WebSocket forwarded.
6. Bodies of at least 2 MB, for firmware updates (F15).
7. A login page is fine, a browser password window is not (F17). The proxy does not pass cookies on to Nova, which has no use for them and little room (F16): `proxy_set_header Cookie "";` in the nginx example.
8. A proxy open to the Internet has its own login: anyone who reaches Nova can start and stop a charge.

With one nginx example, the one of the proxy run. How to install, and that an app or shortcut installed before this version must be removed and installed again: a shortcut stays what it was. Whether Chrome would convert a "DIY" app by itself: not studied. One sentence says that Chrome sends the name of the page to Google to build the app (F5).

### D7. Rejected: a page hosted on GitHub

Dropped by the owner on 2026-12-23: "if the behaviour differs, it is not worth it". It would have worked without a proxy (fetch to a private address passes after one permission). But opening `ws://` from an https page makes Chrome mark the whole host as insecure, refuse the installation and show a red cross in the app, so the live values would have come by polling. Code published on GitHub would also have controlled the charger, and Nova would have had to accept a foreign origin. Firefox and Safari block such a page.

### D8. Size and order

101,654 B leave 746 B under today's 102,400 B. If the real code goes over, the icon in two colours saves about 280 B. No RAM: no firmware source changes; the image grows by about 1.6 kB.

This change goes **before** the UI of `m2-solar-divert`: it is short, and the owner's proxy is ready. Solar adds about 4,330 B: some 106,000 B of the 110,592 B already granted. It can also go after; the second to archive compares the size requirement again.

## Failure table

| Step | Error | Page left or closed | Repeated | Old or missing data |
|---|---|---|---|---|
| Manifest or icon read | No button, page works | Nothing | n/a | Read again at the next load |
| `prompt()` | Button gone until the next load | Nothing installed | One use per event | n/a |
| Package creation at Google fails | Chrome adds a shortcut: no bar, perhaps a badge (F3) | Same | User removes and retries | n/a |
| Request with an expired login | Refused before Nova; nothing applied | As today | Never sent again by itself | Values greyed once the stream is cut, live until then |
| Reload while the charger is off | The proxy's error page | n/a | The user reloads | n/a |

Invariants, each with a test:
- **INV1.** A page opened over http requests no manifest and shows no install button.
- **INV2.** An https page opens only `wss://` on its own host, and sends nothing to an http address.
- **INV3.** The installer token and password never go into a cookie, storage or the address. The help request carries no cookie.
- **INV4.** The N of the 512 px icon stays inside the safe circle, and the picture is opaque.

## Risks

- **R1.** The badge may stay if Chrome cannot build the package for the owner's host name (F3). The probe page was on a public host. Hence the phone check of task 1.5, **before** the button, the help and the guide. If the badge stays, `chrome://webapks` says whether a package exists; stop and report.
- **R2.** iPhone: the wording of the menu, the window without bars and the login kept between Safari and the app are **unverified**, with no iPhone on the bench.
- **R3.** Only nginx was tried. Other proxies follow the same conditions.
- **R4.** Two chargers behind two names give two apps with the same name and icon.

## The icon

`web-ui/public/icon-512.png`, 994 B, in base64:

```
iVBORw0KGgoAAAANSUhEUgAAAgAAAAIAAgMAAACJFjxpAAAADFBMVEXJ82qTtEtcdCsmNQxewtWVAAADkUlEQVR42u3dvY2cUBRAYX4CAgJKoARKYOtxEyAnDl2HnbgETwnIFVDCyCIYWQM4tD08vFrJc49knROOkPiSd3XfrHY3y8zMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMxe7d3nh17Onswfn/z0TwDD/tB89mTx+OT6HMBCA+40YKMB+wsNuNCAmQbcaMBKA3YcMNKAiQZcacCNBqw04GQYBwIuNGCmAQsNuNOAjQakj0EkYKIBVxpwowErDdhxwEgDJhqw0IA7DdhoQGoYxwIuNGCmAQsNWGnAjgNGGjDRgCsNuNGAlQYch3E04EIDZhqw0IA7DdhowOEYhAMmGnClATcasNKAHQeMNGCiAQsNuNOAjQY8DGMAcKEBMw1YaMBKA3YcMNKAiQZcacCNBqw04I9hjAAuNGCmAQsNuNOAjQb8fgwYwEQDrjTgRgNWGrDjgJEGTDRgoQF3GrDRgF/DmAJcaMBMAxYasNKAHQeMwYAvZ8M4CvDxbCeJAnw420miAO/P3hMFGM+GcRhgOBnGYYDuZBiHAeqTYRwGKE92kjBAfrKThAGyr+ljEAfo08cgDtCmj0EcoE4P4zhAmX5THCBP7yRxgORnoYAuuZMEAprkThIIqJLHIBBQJIdxICBL7iSRgOROEglIDuNIQHIniQQkd5JIQHIniQQcd5IxGNAnhnEooE0M41BAahiHAlIvCwVkiZ0kFpD4OBaQuCDGAprjMI4FVMdhHAtIDONYQOKCGAw4XhCDAcedJBhwvCAGA44XxGDA8YIYDHjDN5hPAhyG8bdgwGEYfw8GHIbxj2BA8epPMp4MyHDAQANaGlDTgJIG5DTguJNEA3oa0NKAigYUNCDDAQMN6GhAQwMqGpDTgFeGcQCgpwEtDahpQEkDchrwhl9/eBKgowENDahoQEEDMhww0ICWBtQ0oKQBOQ34204SA+hpQEsDKhpQ0IAMBww0oKMBDQ2oaEBOA86HcRSgpwEtDahpQEkDchrwhr+d9iRARwMaGlDRgIIGZDhgoAEdDahpQEkDchpwspMEAnoa0NKAmgYUNCDDAQMN6GhAQwMqGlDQgOQwDgX0NKClATUNKGlATgNSxyAW0NGAhgZUNKCgARkOGGhARwNqGlDSgJwGHIdxNKCnAS0NqJ8DwP/dsJmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmf3n/QSxXyUDEIm39QAAAABJRU5ErkJggg==
```
