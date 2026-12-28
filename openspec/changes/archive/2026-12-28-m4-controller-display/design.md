## Context

M4 item 2 of the plan. The codec has a text command (`Command::LcdPrint`), used by the debug console only.

Reviewed on 2026-12-28 by an `architect` that had not written it; its corrections are in this text, and so are those of the `safety-reviewer`.

**Base texts.** The modified requirements are taken from `m4-status-led` (`api-auth`, `local-api`, `web-ui`), from `m3-cable-current-detection` (`rapi-protocol`) and from the specs (`rapi-link`).

## Facts

"Controller" is its source, read at 8.1.1, 8.2.0, 8.2.3, 9.0.0 and the present head (`D9.0.0.legacy`, on the test charger, is a 9.0 build with a display). L1 = read in the source or covered by host tests.

| # | Fact | Evidence |
|---|---|---|
| F1 | `$F0 0` stops the controller's own drawing, backlight included, until it restarts. `$F0 1` gives it back and redraws at once | controller, `rapi_proc.cpp` `case '0'`; `main.cpp`, `OnboardDisplay::Init`, `Update` |
| F2 | From 8.2.0 on, the controller draws during a fault all the same. Before (8.1.1), it does not | `main.cpp`, first line of `Update`; commit 324b14e |
| F3 | After a fault, its text and its red stay until Nova writes again. In a hard fault `$FP` is refused with `$NK` | same; `rapi_proc.cpp`, `case 'P'` |
| F4 | A frame holds 10 words at most, and every space starts one: with Nova's sequence number, 5 spaces are left for the text. The controller puts each of them back, runs, first and last included | `tokenize`, `case 'P'`, the same in every version read |
| F5 | A colon matters only as the first character of the last word, which is always Nova's sequence number | `processCmd` |
| F6 | `$FB` takes red 1, green 2, yellow 3, blue 4, violet 5, teal 6, white 7, off 0. On a display set to monochrome any colour lights it | `open_evse.h`, `LcdSetBacklightColor` |
| F7 | The `.core` build of 9.0 has no display: it accepts `$F0` and refuses `$FP` and `$FB` | `targets/m328p/platformio.ini`, `LCD16X2` |
| F8 | A line of 16 characters takes the controller about 5 ms, about what it draws itself each second during a charge | `LiquidTWI2.cpp`, 400 kHz bus; computed, not measured |
| F9 | The controller's warning "high temperature" is not a fault, so Nova hides it. Nova knows the lowered current (`temperature_limited_a`) | `main.cpp`, end of `Update`; `evse-core/src/charger/health.rs` (L1) |
| F10 | With its own button enabled, a long press opens a menu on 8.2, in a fault too; leaving it gives the display back to the controller. While it is open, bit 0x0800 of the vflags is set. `$GS` and `$AT` carry it, but its change alone sends no `$AT`: Nova sees it at the next `$GS`, 5 s at most. Nova turns this button off when it can | `main.cpp`, `BtnHandler::ChkBtn`; `J1772EvseController.h`, `ECVF_UI_IN_MENU`, `ECVF_CHANGED_TEST`; `charger/mod.rs`, `check_button` (L1) |
| F11 | The upstream Wi-Fi firmware sends `$F0 0` at its start and never `$F0 1`: after an update to Nova the display stays as it was | upstream `lcd.cpp` |
| F12 | The link has one command in flight and waits 2000 ms for its answer. An unanswered command counts toward link down, console included, and any matched answer resets the count. A pick with nothing to send must return nothing, or the control loop spins | `rapi/src/link/mod.rs`, `attempt_failed`, `next_deadline_ms`; `replies.rs`, `handle_reply` (L1) |
| F13 | Polls take about 1.5 frames/s | `link/config.rs`, `PollPeriods` (L1) |
| F14 | The `led` task already reads, every 250 ms, the state, the network, the settings and the wake flag, and `StatusLed` holds the rest delay | `firmware/esp32/src/status_led.rs` (L1) |
| F15 | The next change of the schedule is published in local minutes, and only with a time zone and a clock | `charger/types.rs`, `ScheduleStatus` (L1) |
| F16 | The main stack of the release image is about 35,280 B for a floor of 32,768 B; the image is 1,294,544 B for a gate of 1,422,864 B; the UI has 3,989 B left | `m4-status-led`, 1.5 and 1.7 |
| F17 | The simulator splits on runs of spaces and ignores `$F0`: its text is wrong for this change | OpenEVSE_Emulator, `rapi.py` |
| F18 | `Variant::parse` gives `Unknown` for an unreadable version and for the development builds `D8.x`, and `Known` for `D9.0.0.legacy` | `rapi/src/typed.rs` (L1) |
| F19 | The watchdog sees a blocked core 0 and a stopped control turn, not the `led` task stopped alone. It tolerates a stall of 8 s | `firmware/esp32/src/watchdog.rs` (L1) |
| F20 | The guard of the encoder counts words: a run of spaces counts as one | `rapi/src/frame.rs`, `frame_with` (L1) |

No hardware probe decides anything: F1 to F7 and F10 are settled by the source, the look at the display is task 3.1.

## Decisions

### D1 Off by default, one setting
`display_text`: `controller`, `en` or `fr`. The controller's display works today without Nova. Whoever turns this on wants more information and accepts a text that stays if Nova stops.

Nova takes the display only from a controller whose version is known and is 8.2 or later: before, a display left to Nova hides the faults if Nova stops (F2). Any other controller, `D8.x` included (F18), gets `$F0 1` only. The setting is stored all the same; the page states the condition in a fixed line.

### D2 The link holds the screen wanted, not a queue
The runtime gives a level: the controller's own text, or two lines and a colour. The link keeps what each character shows, unknown at first, and sends one frame when nothing else waits, the console included:

1. who writes, if the controller was not told since the sync: `$F0 0` or `$F0 1`;
2. the first characters that differ, up to the last one or to the fifth space (F4);
3. the colour, if it differs.

Frames are 250 ms apart. 60 s after each `$F0 0` it sends `$F0 0`, both lines and the colour again: the console, an unseen restart or a menu too short to be seen is so corrected.

While a menu is open (F10) no display command leaves, not even `$F0 1` or in a fault: it would damage the menu, or let the controller write over it. When it closes, what is shown is unknown and everything is sent again.

An unchanged line costs nothing, a new line one or two frames, a screen taken over six or so.

### D3 One rule for every failure
After a display command refused or not answered, what it wrote is unknown and no display command leaves for 10 s. Its answer or its failure neither adds to the count of link failures nor resets it, so a dead link is seen at most one exchange later. This covers a controller without a display (F7, one refused frame every 10 s), the start of a hard fault (F3) and a lost answer. No counter, no "display absent" state.

### D4 A fault gives the display back
In a fault state seen by the link, it acts as if the controller's text were wanted: `$F0 1`, then nothing. The controller draws a fault by itself (F2), but only as it starts: a `$FP` that leaves just before Nova reads the fault can write over the message, and `$F0 1` draws it again. This one does not wait for the 10 s of D3; if it fails itself, it is sent again 2 s later. When the fault ends, the display is taken again (F3). For a failed self-test without the state, the text module asks for the controller's text: it does so whenever the colour is red.

### D5 The controller's text is also asked for
With the option off, `$F0 1` leaves once per sync. It repairs F11, and a display that a crash left to Nova before the option was turned off. Nothing is sent before a restart of Nova: the text stays a few seconds, and the restart path does not change.

### D6 Real spaces, and a colon
Upstream sends the character 0xFE instead of spaces: one word, whatever the length. Rejected: it is blank only if the display has the right character set, and it would save one frame on some lines. The codec takes up to 5 spaces anywhere, and a colon (F5). The console keeps its strict check.

### D7 A pure text module, in the task of the light
A module of `evse-core` gives the two lines from the state, the meter, the schedule, the address and the language. The `led` task (F14) calls it and hands the screen to the control core in one shared cell, with the time it was made. Older than 10 s (F19), the control core asks for the controller's text; before the first one, the link sends nothing. `StatusLed` also says when it rests, so there is one delay and one wake rule for both. The backlight is `status_led::colour`, off at rest, except during a charge: a dark display cannot be read, and the button that wakes it also pauses the charge.

The lines are built in a function that is not inlined. The static data of the whole change stays under 512 B.

### D8 Few frames
Figures and the second line change every 4 s at most, a new state at once. The rotation has three details, not seven, and stops at rest. During a charge this is at most 1 frame/s beside F13; at rest, only the repeat of D2.

### D9 Names
The resource is `installer/display-text`, on the page `display`: `installer/controller/display` is the kind of display fitted, this one is who writes on it. The page is "Light and screen", « Voyant et écran »: the UI already says "screen" and « écran » for this display. The kind of display (`installer/controller/display`) moves from the page Firmware to this one, with its access (owner, 2026-12-28): both settings are about the same screen.

### D10 One entry of the system record
Entry 6, a number. Unknown value: the controller's text, so that a language of a newer image does not make the record unreadable. Same store path and revision as the light.

### The texts
Read by the owner in 1.2. No accent: the character set of the display is not known. If several causes hold a pause, the first in this order is shown. A pause by the controller comes before the causes that end by themselves, since only a resume ends it (safety review, 2026-12-28). The next start or end is not shown when it would change nothing: a Boost, a limit or a goal reached, a pause that only a resume ends, a charger disabled.

| State | English | French |
|---|---|---|
| unknown | `State unknown` | `Etat inconnu` |
| no vehicle | `Ready       16 A` | `Libre       16 A` |
| vehicle, no charge | `Plugged in  16 A` | `Branchee    16 A` |
| charging | `Charging  15.8 A` | `En charge 15,8 A` |
| current lowered by the heat | `Hot: max 12 A` | `Chaud: max 12 A` |
| mode Off | `Charging off` | `Charge arretee` |
| paused by the user | `Paused` | `En pause` |
| update | `Updating` | `Mise a jour` |
| heartbeat, controller or setting refused; load shedding without its meter | `See the web page` | `Voir la page web` |
| paused by the controller | `Paused (charger)` | `Pause (borne)` |
| session limit, or the goal of the schedule for this vehicle | `Limit reached` | `Limite atteinte` |
| schedule | `Scheduled later` | `Attend l'heure` |
| below the minimum, solar | `Waiting for sun` | `Attend le soleil` |
| below the minimum, load shedding with its meter | `Home power high` | `Delestage` |
| below the minimum, other | `Current too low` | `Courant trop bas` |
| minimum off time, resuming | `Starting soon` | `Reprise bientot` |
| disabled | `Disabled` | `Desactivee` |
| second line: energy, once above 0 | `Session 12.4 kWh` | `Charge 12,4 kWh` |
| second line: next change within 24 h | `Starts 22:00`, `Ends 06:00` | `Debut 22:00`, `Fin 06:00` |
| second line: address | `192.168.1.42` | same |

## Failure modes

| Step | Failure | Result |
|---|---|---|
| any display command | refused, or no answer | D3: silence for 10 s, the link stays up; a control frame waits 2000 ms at worst, as behind a poll |
| | late answer | dropped by its sequence number, as for every command |
| | pause, limit or pulse decided meanwhile | it is the next frame; the rest of the screen waits |
| | newer text meanwhile | the next frame comes from the newer text |
| | link down | nothing is sent: the last text and backlight stay until the next sync, then everything is sent again. The controller shows its faults (F2) |
| | controller restart | its own text until the next sync, then everything is sent again |
| | a menu is open (F10) | nothing leaves once the menu is seen. In the 5 s before, a frame can damage it until the next press |
| `$F0 0` | Nova stops for good | the last text stays until the controller restarts; described in the guide. The controller still shows its faults: older versions are never taken (D1) |
| | version older than 8.2 or not known | never sent |
| | Nova crashes or restarts | the last text stays a few seconds, then the display is taken over again |
| | the controller restarts unseen | its own text, for 60 s at most (D2) |
| `$F0 1` | lost | sent again 10 s after the failure, in a fault 2 s after |
| `$FP` | sent as a fault starts | refused, or drawn over by the controller at `$F0 1` (D4) |
| `$FB 0` | the wake is lost | corrected after 10 s |
| shared cell | the `led` task stops alone | the watchdog does not see it (F19): after 10 s the controller has its display back (D7) |
| | the published state is older than 1000 ms | "State unknown" |
| store | write fails, power cut, two writes at once, unreadable record | as for the light: the old or the new setting, or the controller's text |
| rollback | an older image runs | it knows nothing of the display: the last text stays until the controller restarts, faults apart (F2) |

Invariants, each with a test in 1.1:
- no display command is picked while any other frame could be;
- no answer to a display command and no failure of one, except a `$NK` without a sequence number that comes after its 2000 ms, as for any command, changes the count of link failures, up or down, the state of the charge or any other frame's content;
- no `$F0 0`, `$FP` or `$FB` leaves for a controller older than 8.2 or of unknown version;
- no display command leaves while the last vflags read say that a menu is open;
- a dead link is reported at most 2000 ms later than without a display;
- no `$FP` or `$FB` leaves between a fault state read and the end of that fault, nor outside a sync;
- a frame never has more than 31 bytes or 10 words, each space counted;
- with the same screen wanted, no display frame but the repeat.

## Answers of the owner, 2026-12-28

Three details on the second line and 24-hour times; the screen stays lit during a charge; the texts of the table and the name "Light and screen", « Voyant et écran ».

## Risks / Trade-offs

- [A frozen "charging" text after a failure of Nova] → D1, F2, the guide.
- [More traffic on the safety link] → D2, D8, the invariants, and the measures on the test charger (tasks 3.2). The night planned before archiving was waived by the owner on 2026-12-28.
- [Size: about 6 to 8 kB of image and 0.5 to 0.8 kB of UI, estimates] → recorded in 1.5 and 1.7.
- [The test charger has one controller version, and no test makes it draw a fault] → 8.2 and the display in a fault rest on F1 to F7 and F10; said in the task report.
