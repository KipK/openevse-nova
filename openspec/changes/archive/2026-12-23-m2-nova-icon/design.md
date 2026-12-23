# Design: m2-nova-icon

Not on the safety path: static files and one line of `main.ts`. No `safety-reviewer`.

## Facts

Read or measured 2026-12-23. "Prototype" is a throwaway build of the page below, deleted. Browsers: Chromium, Firefox and WebKit of Playwright 1.66.0; WebKit is not Safari itself.

| # | Fact | Evidence |
|---|---|---|
| F1 | Chrome for Android, "Add to Home screen": without a manifest icon it takes the largest icon stored for the page. The tab icon is stored too, at up to 192 px | Chromium 159.0.8154.112 (stable), `installable_icon_fetcher.cc` `FetchFavicon`, `favicon_driver_impl.cc`, `favicon_handler.cc:29` |
| F2 | It accepts an SVG in a data address, and draws it at the size asked | same version, `image_downloader_impl.cc` `ImagesFromDataUrl`, `DecodeSVG`. Result on a phone: **unverified**, task 3.1 |
| F3 | A page on plain http is never installed as an app, only as a shortcut that opens in the browser | same version, `installable_evaluator.cc:279`, `NOT_FROM_SECURE_ORIGIN`; `add_to_homescreen_data_fetcher.cc` |
| F4 | An `apple-touch-icon` link makes Chrome for Android download that file as well | `favicon_driver_impl.cc`, `TOUCH_LARGEST` handler |
| F5 | iOS: PNG through a link, or, without a link, `apple-touch-icon.png` at the root of the site | Apple, "Configuring Web Applications" (archived guide). On an iPhone: **unverified**, no iPhone on the bench |
| F6 | WebKit ignored icons in data addresses until 2025-02-14 | WebKit commit `5adcddb4` (bug 287559). Older Safari keeps no tab icon, as today. Whether iOS accepts one for the home screen: **unverified** |
| F7 | Without an icon link, browsers request `/favicon.ico` on their own; with one they do not. Nova answers 404 to it | WebKit `DocumentLoader.cpp` `startIconLoading`; `tests/l2/test_assets.py` (unknown path) |
| F8 | The server has 7 HTTP connections on the station and 3 on the access point. Three were needed there because a socket just closed is not listening again when the next request comes | `firmware/esp32/src/net.rs:37-47` |
| F9 | A request holds 2,048 B of heap while it lasts, whether the answer is a file or a 404. Files are sent from flash | `firmware/esp32/src/http.rs:12-16`, `:102` |
| F10 | On the access point, a foreign host gets the redirect to the setup page before any file is looked up | `http.rs:522-537`; `test_captive.py` (`/success.html`, `/favicon.ico`) [L2] |
| F11 | `build.rs` embeds every file of `ui/` and knows `png` | `firmware/esp32/build.rs`, `content_type_of` |
| F12 | The policy has no `style-src` and no `img-src`: a `<style>` and a data icon are allowed. `script-src 'self'` forbids an inline script, so the page cannot notice a failed `app.js` by script | `crates/api/src/ui.rs`; prototype, no violation in the three browsers [L1] |
| F13 | The application shows a complete page as soon as it is mounted: header, "Waiting for charger data", then its own connection, PIN or setup page | `web-ui/src/App.svelte`, `Charge.svelte` (`statusKey`) |
| F14 | A CSS delay works as a timer: the ring, delayed 0.5 s, shows only on a load slower than that (script after 0.37 s: not seen) | prototype, three browsers; `e2e/boot.spec.ts` [L1] |
| F16 | In an SVG whose `viewBox` starts below zero, `transform-origin: 50% 50%` turned the ring around the wrong point. `15px 15px` is right | prototype, three browsers [L1] |
| F17 | Size with the compressor of the gate: 99,060 B before, **100,072 B** after (owner's changes of 2026-12-23 included), picture 364 B as a file. 2,328 B stay free | `cargo test -p api --test ui_budget` [L1] |
| F18 | The picture at 180 px: 2 colours 286 B, 4 colours 379 B, 16 colours 503 B. 4 colours show smooth diagonals | same [L1] |

## Decisions

### D1. Tab and Android: one SVG inside the page

The icon link holds the drawing as a data address. No file, no request, sharp at every size (F1, F2).

Rejected:
- **A manifest.** On http it gives neither an app nor its own window (F3), and costs a file and a request.
- **An `apple-touch-icon` link.** Android would then fetch a file at the first load, beside `app.js`, the state and the event stream, with three connections on the access point (F4, F8). It is the **planned fallback** if task 3.1 shows a wrong icon: one line, `<link rel="apple-touch-icon" href="/apple-touch-icon.png">`, and the sentence "no request" of the spec then excepts Android's first visit.

### D2. iPhone: one file at the documented address, no link

`/apple-touch-icon.png`, 180 by 180, opaque: iOS rounds the corners itself. A picture in a data address would save the file but rests on F6. Nobody can test it here, so the documented way wins. Nothing asks for the file at load on the other systems.

### D3. The drawing

In a 30 by 30 square: `M8 22V8h4l6 8.4V8h4v14h-4l-6-8.4V22z`, `#26350c` on `#c9f36a`, corners of 7. These are the light colours of the header, in both themes: an icon has one look. The header keeps its text letter.

### D4. The loader is HTML and CSS only

Everything is in `index.html`. The N shows from the first paint; only the ring waits 0.5 s, then turns without end (owner, 2026-12-23: the logo must be seen, the page loads in 0.37 s at home). No sentence and no reload link for a page that never starts: "just the loader" (owner, 2026-12-23). For a screen reader the container is a `progressbar` named "OpenEVSE Nova", with no visible text; what TalkBack says is **unverified**.

### D5. It goes when the application is mounted, not at the first state

`main.ts` removes `#boot` right after `mount()`. The application then has something to say in every case (F13). Waiting for the first state would hide the messages for an unreachable charger, the PIN page and the setup, and would need a rule for each. `mount()` first, removal second: if the start fails, the loader stays.

On a normal load the loader and the application share the background, and the N stays centred until the whole page replaces it (the header's N is the application's own). Chromium screencast, both themes, script after 0.37 s [L1].

### D6. Colours

The page follows the system, because the stored theme cannot be read without a script. Someone who forced the other theme sees the system's colours while loading; today they see white. The four colours are copies of `--bg` and `--ink`, and a test keeps them equal.

### D7. HTTP server: nothing changes

At load, the page makes the same requests as today. An iPhone that asks for the picture now gets 364 B instead of a 404, with the same connection and the same heap (F9). `/favicon.ico` and other icon names keep their 404. On the access point, a foreign host still gets the redirect (F10).

### D8. Size

100,072 B fits the present budget. `m2-solar-divert` needs about 4,330 B and already asked for 110,592 B: without this change it would reach 103,390 B, with it about 104,400 B. Its request stays as it is, needed and sufficient.

## The page

`web-ui/index.html`: the icon link, the `<style>`, the `noscript` style and `<div id="boot">`.

`web-ui/public/apple-touch-icon.png`, in base64:

```
iVBORw0KGgoAAAANSUhEUgAAALQAAAC0AgMAAABAo+6hAAAADFBMVEXJ82qTtEtcdCsmNQxewtWVAAABG0lEQVR42u3Tuw2DQBBF0QUCAgJKoARKwJ1BZ6YESqAEAgICPpbwrC074d2MYG620on2aULwPM/zPM+7ccfZ4/d5oXukR6QXpDekD6Y7pAekJ6QXpHek4/ai7pEekZ6RXpHekbbtVT0gPSG9IL0hfTDdIT0iPSO9Ir0jfR6ErnukR6QXpDekD1W3cXtJ1/EgJF3Gg5B0Hj9F0kncXtLhadtrurHtNV3Z9pou7CA0ndlBaDp+iqbtUzpR2/aitu1FbduLOn0fhKj/z+JCt0jXSBdIZ0gnSNv2qm6QrpDOkU6RDky3SNdIl0jnSKdIf7eXdIN0hXSBdIZ0gvTnUzRdI10inSOdIh2YbpGukC6QzpBOLrTneZ7ned4NegFWYBpFGzrMOgAAAABJRU5ErkJggg==
```

## Failure table

| Step | Network cut or file missing | Script error | Very slow link | JavaScript off |
|---|---|---|---|---|
| `index.html` | The browser's own error page, as today | n/a | The browser's own progress | "needs JavaScript", no loader |
| `app.js` | N and turning ring, without end (today: blank). The user reloads from the browser | Same | N and ring, then the application | n/a |
| After `mount()` | Loader gone, the application's own messages | As today | As today | n/a |
| `/apple-touch-icon.png` | The phone makes up an icon, as today | n/a | n/a | n/a |

Invariants, each with a test in task 2.1:
- **INV1.** Once the application is mounted, `#boot` is not in the page.
- **INV3.** The page requests only `/`, `/app.js` and the API at load.

(INV2 went with the 15 s sentences, owner, 2026-12-23.)

## Risks

- **R1.** The Android icon rests on source code, not on a phone (F2). Task 3.1, with the fallback of D1.
- **R2.** The iPhone icon stays unverified until someone with an iPhone adds the page.
- **R3.** `m2-online-help` and `m2-solar-divert` modify the same size requirement. This delta contains the exception of the first, so it is archived after it. The delta of the second must take this wording, with its own figure.
