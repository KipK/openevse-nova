## Context

M4 item 7 of the plan. Nothing in the firmware uses the LEDs, or GPIO17 on hardware.

Reviewed on 2026-12-27 by an `architect` that had not written it; its corrections are in this text.

**Base texts.** This change starts from the specs as they are once `m3-cable-current-detection`, `m3-settings-by-subject` and `m3-controller-installer-tools` are archived, in that order. Every modified requirement takes the text of `m3-settings-by-subject`:
- `api-auth`: "The installer chooses which pages ask for the password", "Three pages always ask for the password";
- `config`: "The choice of the open pages fails closed";
- `http-server`: "The embedded UI fits its gzip budget";
- `local-api`: "Open pages resource", "State carries the installer resource revisions";
- `web-ui`: "Settings are split into sections with planned placeholders", "The UI is served from the firmware image within its size budget".

## Facts

L1 = read in the source or covered by host tests. "esp-hal" is 1.3.0, the version in use, read in its source.

| # | Fact | Evidence |
|---|---|---|
| F1 | On `openevse_wifi_v1`, 4 MB and 16 MB, upstream drives 14 WS2812 on GPIO17, in the order green, red, blue | upstream `platformio.ini`, `LedManagerTask.cpp`. The number on a real board: unverified, task 3.1 |
| F2 | Upstream's other boards have 4 LEDs on GPIO26 (TFT v1) and GPIO18 (S3 LCD). Neither is a target of Nova | upstream `platformio.ini` |
| F3 | WS2812 send nothing back: a board without them cannot be told from one with them. They keep their colour while powered, through a reset of the ESP32 | WS2812 protocol; plan M4 |
| F4 | On hardware RAPI is on GPIO1/3 and the log on GPIO16: GPIO17 is free. Emulator images have RAPI on GPIO17/18 | `firmware/esp32/src/board.rs`, `main.rs` (L1) |
| F5 | 14 LEDs are 336 pulse codes, about 0.42 ms. With the end marker they need 6 blocks of 64 codes, which a channel can take as a group; the first write takes up to 383. Nothing else in Nova uses the RMT | esp-hal, `rmt.rs`, `rmt/writer.rs`; `rmt.channel_ram_size` of its metadata |
| F6 | So the whole frame is in the memory of the RMT before it starts, and nothing is refilled: neither Wi-Fi nor a flash write can disturb it | from F5. In light: unverified, task 3.1 |
| F7 | `transmit` blocks until the frame is out, needs no interrupt, and returns an error if the frame was cut | esp-hal, `rmt.rs`, `transmit` |
| F8 | The main stack of the release image is 35,472 B, for a floor of 32,768 B in the linker: static data can grow by 2,704 B. Its high-water mark was 18,172 B on esp32s3 | release build of 2026-12-27; tasks of `m3-settings-by-subject`, 3.3 (L2) |
| F9 | Every core 0 task shares one executor: one that never returns stops them all, and the watchdog restarts Nova | `main.rs`, `watchdog.rs` (L1) |
| F10 | `EVENTS` has one reader, the `events` task. A second reader would take events away from the web clients | `firmware/esp32/src/events.rs` (L1) |
| F11 | The charger emits `Button` for a press reported by the controller, so only when Nova owns the front button, and `Warning` for its own warnings | `evse-core/src/charger/mod.rs`, `types.rs` (L1) |
| F12 | A snapshot is published every 500 ms at most, and is not shown as current after 1000 ms. A failed self-test closes the gate `controller_fault` without the status `fault`; the UI is red for both | `api/src/state.rs`; `web-ui` spec, status block (L1) |
| F13 | Without the home network, Nova goes back and forth between joining and its access point, for as long as it lasts | `firmware/esp32/src/wifi.rs`, `config::wifi::WifiPolicy` (L1) |
| F14 | For a pause, the controller lights its display white with a vehicle and violet without; upstream's LEDs do the same | `open_evse/main.cpp`, `EVSE_STATE_SLEEPING`; upstream `evse_man.cpp`, `getStateColour` |
| F15 | `installer/system`, `voltage` and `host-names` are three documents of one record, through one store path and one revision. `system_digest` lists its fields by hand: a new one is forgotten without an error of the compiler | `api/src/route.rs`, `SystemUpdate`; `installer.rs`, `stage_system`; `revision.rs` (L1) |
| F16 | A page that can be open has a bit; an unknown or new one is clear in every stored choice, so protected. Bits 0 to 8 are used | `config/src/pages.rs` (L1) |
| F17 | The UI has 909 B left under 126,976 B. This page takes 0.6 to 0.9 kB, and `m3-schedule-random-start` about 0.3 kB before it | release build of 2026-12-27; the two sizes are estimates on the present `app.js`, not builds |
| F18 | In full white, 14 LEDs may draw 0.5 to 0.8 A. What the board can supply is not known; upstream allows full brightness and defaults to half | common WS2812 figures, unverified; upstream `emonesp.h`. Task 3.2 |

## Decisions

### D1 Our own small driver on the RMT
One pulse code per bit, 6 blocks (F5), the blocking `transmit` (F7), no interrupt and no new crate. It holds core 0 for 0.42 ms per frame, so at least once a second (D3).

The frame of 1,348 B is built in a function that is not inlined, on the stack, and never lives across an `.await`: in the state of the task it would be static data and take half of what F8 leaves. The static data of the whole change stays under 512 B.

Rejected: an async transmission (an interrupt handler, and a frame to keep for its duration); a crate (none does more here).

By F5 and F6 no hardware probe decides anything before the implementation: the look at the LEDs is task 3.1.

### D2 Logic apart from the driver
A pure module of `evse-core`: the status, the gate `controller_fault`, the network, the settings, "wake" and the time give a colour, an effect and a brightness. The colour is a function of its own, which `m4-controller-display` will use for its backlight. Tested on the host; the firmware only renders.

Order: unknown, white; fault, red; then the other states. Nova's own warnings never change the colour.

### D3 One task that looks four times a second
Every 250 ms the task reads the snapshot, the network, the settings and the wake flag. It sends a frame when the output changed, and the same one again every second: by F3 a frame lost on the wire is not seen, and a fault, steady red, would have no next change to correct it. Slow blinking is 1 s on and 1 s off, fast blinking 250 ms each: whole ticks.

- Network: station up, steady; else access point up, slow; else fast. A phone joined to the access point changes nothing.
- Wake: by F10 the `events` task raises a flag for `Button` and `Warning`; the LED task takes it. A lost event costs one delay of light.
- A press is seen only when Nova owns the button (F11). Otherwise the change of state that it causes wakes the light.

### D4 Rest is a delay, and the network does not end it
Rest comes after a delay without a new colour, a press, a warning or a new LED setting. It is never a time of the day. By F13, a network that is lost would light the LEDs all night if a new effect counted, so it does not, and neither does the blinking itself.

There is no "never": whoever wants a steady light sets both brightnesses to the same value. The rest brightness is never above the normal one: the lower of the two applies. It is 5 % by default (owner, 2026-12-28, after a look at the charger): the state stays readable at night without lighting the place.

### D5 The controller's colours, but for one
Violet for every pause, also with a vehicle, where the controller shows white (F14): here white means "unknown". The guide says it, until `m4-controller-display` gives both the same colours.

### D6 Three entries of the system record
`led_brightness_pct`, `led_rest_brightness_pct` and `led_rest_delay_s`, numbers 3 to 5. Not the user record: that one is written for Off, and nothing else should make it change. The store path and the revision exist (F15); the document is a fourth one of the record, but it applies at once, so its answer is the document, not "restart required".

### D7 A page of its own
Page `display` in the API, bit 9 (F16); "Light" and « Voyant » in the UI, group Charger, before Firmware. Protected until the installer opens it, on new and on updated units. The name in the API is wider than the label because `m4-controller-display` will share the page. Route `/api/v1/installer/led`, under `/installer/` like every setting but the schedule.

### D8 The task runs on every image, the driver on hardware only
By F4 an emulator image must not touch GPIO17. There the task runs with everything but the driver, and test images log each change of colour, effect and brightness, never each blink. The emulated chain can so prove the path from the controller to the output.

### D9 The size limit of the UI: 131,072 B
+4,096 B, decided by the owner on 2026-12-27, for this page and for `m4-controller-display`: by F17 the present limit does not hold both changes for sure. It is the first task, so that no later one waits for it. The release image keeps 144,448 B under its gate before this change, so it has room for the whole new limit.

## Failure modes

| Failure | Result |
|---|---|
| Snapshot older than 1000 ms, control core stalled | white |
| Link to the controller lost | white, then rest like any state |
| Panic | the last colour stays until the restart, then the test runs |
| Driver refuses to start, or a frame is cut | logged once; everything else runs; after a cut or lost frame the right one follows within 1 s |
| `transmit` never ends | F9: the watchdog restarts Nova. The start test sends the first frames, so this shows at the first start of an image, before it is marked valid |
| Write of the settings fails | 503, the old settings stay in force and stored |
| Power cut during the write | the old or the new settings, and the rest of the record is intact: the store path of today |
| Two writes of the system record at once | one 200, one 503, as today for its other documents |
| Settings unreadable | with the record: defaults |
| Older image after a rollback | it drops the entries when it writes the record; the defaults come back later |
| Board without LEDs | the frames go nowhere; nothing is logged |

## Risks / Trade-offs

- [Colour wrong for a moment after a crash] → a few seconds, until the watchdog restarts Nova.
- [Full white draws more than the board can give] → 40 % by default; checked at 100 % in task 3.2 (F18).
- [Someone wakes the light with the front button] → a press also pauses or resumes the charge; the guide says it.
- [Image size] → recorded in 1.5.
