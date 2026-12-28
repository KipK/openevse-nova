# nova-rapi-relay

Test relay between the emulated ESP32 UART (a TCP server, e.g. `esp-emu --uart1-tcp`) and the
OpenEVSE controller simulator (a TCP server). It connects to both as a client, reconnects forever,
logs every frame, injects faults on command and can emulate real-controller framing (strict mode).
Python >= 3.11, stdlib only. Tests need pytest.

## Run

```sh
python -m nova_rapi_relay --esp 127.0.0.1:5556 --evse 127.0.0.1:8023 \
    --control 127.0.0.1:5558 --log relay.log [--strict] [--augment [--no-button]]
```

`--control` is refused unless it binds 127.0.0.1 (the control port is unauthenticated).

## Control interface

Line-based TCP on the control port; each command gets one reply line, `ok` or `err <msg>`
(`status` replies `ok key=value ...`).

| Command | Effect |
|---|---|
| `drop <n>` | drop the next n `$OK`/`$NK` responses (logged as dropped) |
| `delay <ms>` | delay every response by ms (`delay 0` to clear) |
| `corrupt-next` | bad checksum on the next response |
| `drop-write` | (`--augment`) the next installer write (`$FF`, `$SL`, `$SA`, `$S0`, `$FC`, `$SC n`, `$SC n M`; not `$SC n V`) is applied and its reply lost. `drop <n>` does not reach the replies the relay makes itself |
| `inject esp\|evse <line>` | send `<line>` (starting with `$`, no checksum) toward that side; relay appends `^XX` and CR |
| `garbage esp\|evse <hex>` | send raw bytes toward that side |
| `cut <seconds>` | no bytes pass in either direction for that long; traffic during the cut is lost |
| `strict on\|off` | toggle strict framing |
| `status` | connection state and pending faults |
| `state` | (`--augment`) `ok hb_interval= hb_current= hb_trigger= hb_expired= locked= lock_flag= boot_lock= voltage_mv= flags= evse_state= hot= commanded= level= kept_l1= kept_l2= hw_max= hw_written= cable= selftest= ground= stuck_relay= overheat= ammeter= faults=` |
| `screen` | (`--augment`) `ok` and a JSON object: `writer` (`controller` or `nova`, who writes the display), `colour` (last `$FB`, `null` none) and `lines` (two of 16 characters; `~` where the controller's own text is) |
| `hot half\|quarter\|off` | (`--augment`) the controller's thermal throttling, see below |
| `cable 13\|20\|32\|63\|none\|short` | (`--augment`) what the PP pin reads at the next plug-in or start (initial 32): a rating, no resistor, a short circuit |
| `selftest fail\|ok` | (`--augment`) the GFCI self-test result at the next start (initial ok) |
| `ground fail\|ok`, `stuck-relay on\|off` | (`--augment`) what the ground and stuck relay checks find at the next start (initial ok, off) |
| `stuck-relay now` | (`--augment`) the relay sticks while running: with the check on, not boot locked and the relay open, state 0x08 and flag 0x0002 until a restart |
| `menu diode\|vent\|ground\|relay\|selftest\|temp on\|off`, `menu display mono\|rgb` | (`--augment`) a setting changed on the controller's own display: nothing on the line (level and maximum: `level`, `maximum`) |
| `fr-real on\|off` | (`--augment`) `on`: `$FR` as a controller does it, no reply, `$AT 00` at once, deaf until the `$AB` (initial off: the simulator's `$OK`, and the relay keeps answering) |
| `fr-delay <s>` | (`--augment`) seconds from a `$FR` to its `$AB` (initial `--fr-boot-delay`, 5), e.g. 14 for a slow start |
| `lose-fr` | (`--augment`) the next `$FR` never reaches the controller |
| `overheat on\|off\|slow` | (`--augment`) a sensor reads too hot: state 0x0A while the temperature check is on, without a vehicle too. `slow`: without a vehicle it also listens only once every 5 s |
| `ammeter <scale> <offset>` | (`--augment`) the calibration kept (initial 220 0) |
| `faults <gfci> <ground> <relay>` | (`--augment`) the fault counts (0 to 255) in place of the simulator's |
| `sa-build signed\|unsigned` | (`--augment`) `unsigned`: an older build, `$SA` reads `-135` as `-2865` |
| `fc-build on\|off`, `rgb-build on\|off` | (`--augment`) `off`: `$FC` gets `$NK` (a 9.0 before 2026-02-03); `$S0` gets `$NK` (a monochrome display, flag 0x0100) |
| `lcd-build on\|off` | (`--augment`) `off`: a build without the 16x2 display commands, `$FP` and `$FB` get `$NK`, `$F0` is still accepted |
| `pp-build on\|off` | (`--augment`) `off`: a build without PP detection, `$FF P` gets `$NK` |
| `version <firmware>\|off` | (`--augment`) the version in `$GV` and `$AB`, e.g. `version D9.0.0.legacy` then `reboot` (`off`: the simulator's 8.2.3) |
| `level 1\|2` | (`--augment`) the service level, as set by `$SL` from another tool |
| `maximum <A>` | (`--augment`) the maximum kept for the current level, as set by `$SC <A>` (refused silently while hot) |
| `hwmax <A> [written]` | (`--augment`) the hardware maximum: unwritten, as the build's (80, 32 on some 8.2 builds), or already written |
| `reboot [lock\|nolock] [volatile-hb] [no-ab]` | (`--augment`) simulated controller reboot: sends `$AB 00 8.2.3` to the ESP; keeps the heartbeat interval/current (EEPROM), clears the trigger and restarts the timer, resets voltage and re-locks if the boot lock is enabled (`volatile-hb` also clears the heartbeat); `nolock` also disables the boot lock (flag 0x2000), `lock` re-enables it; `no-ab` is a lost reboot notice: everything above happens (the `$SV` voltage is forgotten, the lock flag is applied as asked) but no `$AB` is sent, so only the link's own checks (the `$GG` voltage, the boot-lock flag in `$GS`) can notice the reboot, e.g. `reboot nolock no-ab` |

Example: `printf 'inject esp $AB 00 9.0.0.core\n' | nc -q1 127.0.0.1 5558`

## Strict mode

* ESP->EVSE: `:SS` stripped (seq id remembered, FIFO), checksum recomputed, CR line end.
* EVSE->ESP: `$OK/$NK` get the matching ` :SS` appended and the checksum recomputed; CR only (LF removed).
  Async `$AT $AB $AN $WF` are passed through with the checksum recomputed and CR line end.
* Commands longer than 31 bytes (whole line, `$` through the checksum, as received from the ESP, CR excluded)
  are silently dropped and not forwarded. Empty lines are dropped.
* A command with an invalid checksum is not forwarded: the relay answers `$NK^21` without sequence id, like the real controller (`rapi_proc.cpp` tokenize failure). Without `--strict` it is forwarded unchanged.

## Controller augmentation (`--augment`, needs `--strict`, off by default)

The OpenEVSE_Emulator simulator answers `$NK` to `$GY $SY $SV $SB $FF` and its `$GE`/`$GC` fields differ from
a real controller. With `--augment` the relay emulates the controller behaviour itself (state in
`nova_rapi_relay/augment.py`, injectable clock) so L2 tests can exercise heartbeat, boot lock and `$FF` paths.
Intercepted commands are answered with strict framing (seq id echoed, checksum, CR) and not forwarded;
everything else is forwarded as before. Bad checksums still get `$NK^21`. Controller 8.2.x behaviour:

| Command | Reply / effect |
|---|---|
| `$SY <i> <a>` | set heartbeat (interval s, fallback A; 0 disables), clears the trigger, resets the timer; `$OK <i> <a> <trigger>`. `$SY 0 0` after a miss restores the max current (`$SC 32 V` to the simulator) |
| `$SY` | pulse: `$OK <i> <a> <t>`, or `$NK <i> <a> 2` if a miss is unacknowledged (the timer is reset either way) |
| `$GY` | `$OK <i> <a> <trigger>` (trigger 0 never, 2 missed and unacknowledged, 1 missed and acknowledged) |
| expiry | no pulse for more than `i` s: trigger = 2, and if the commanded current (last `$SC n` seen) is above `a`, `$SC <a> V` is sent to the simulator (its reply is swallowed); logged as `EVENT heartbeat expired`. Works during a `cut` |
| `$SY 165` | acknowledge: trigger 2 -> 1 and `$SC <max> V` (the kept maximum) to the simulator; logged as a WARNING, the Nova link must never send it. Wrong cookie: `$NK` |
| `$SV <mV>` | `$OK`, remembered; the simulator's `$GG` voltage field is rewritten to it |
| `$GC` reply | the simulator's fourth field (its last `$SC`, the relay's heartbeat fallback included) is replaced by the controller's configured maximum (32 unless changed, see below; the second field is 24 at level 1), Nova would otherwise read each decrease as a lower controller maximum |
| `$GU` reply | the simulator's `$OK <Wh> <Ws>` (second field exactly 3600 times the first) is swapped to the controller's `$OK <Ws> <Wh>` order, so Nova's session energy is not 0 |
| `$SB` | `$OK 0`, clears the boot lock (set only at a start, if enabled then: `$FF L 1` changes nothing before the next one. `$FF L 0` ends the wait at once, `locked=0`, while the flag 0x4000 stays, `lock_flag=1`, until `$SB` or a restart); `$OK 1` (refused) if the last state seen from the simulator (`$GS`/`$AT`) is a fault state 0x04-0x11. While locked (after start and after `reboot`) the vflags of the simulator's `$GS` reply and of async `$AT` carry 0x4000, which is what makes a link send `$SB` |
| `$FR` | forwarded to the simulator (its `$OK`, no reboot, no `$AB`), then the controller's reboot after `--fr-boot-delay` seconds: `$AT 00 00 16 4000` (the boot state `Init()` forces, boot lock flag) and `$AB 00 8.2.3` (default 5; the controller source puts it at about 4.5 to 9 s, unmeasured), the boot lock back if enabled (`state`: `locked`; the `$AT` vflags are `0000` otherwise) |
| `$FF <letter> <0\|1>` | `$OK`, updates the flags word (letters B D F G L O P R T V Z, E accepted without a flag); anything else `$NK`. With `--no-button` (a controller built without `BTN_MENU`, as the 9.x Wi-Fi builds) `$FF B` gets `$NK` too, with the sequence id, and changes nothing. `$GE` flags field (`%04x`) is replaced by this word (initial 0001) |
| `$GF` reply | the simulator's three fault counts, printed in decimal, are re-printed in hexadecimal as the controller does (`%x %x %x`) |

**Maximums, service level, self-test, cable** (changes `m3-controller-installer-tools`, `m3-cable-current-detection`):

| Command | Reply / effect |
|---|---|
| `$SC <n>` | kept for the current level (1: 12 A initially, 2: 32 A) and applied, between 6 A and 24 A (level 1) or the hardware maximum; `$NK <applied>` when clamped or, while hot, a raise |
| `$SC <n> V` | above the kept maximum (or the cable rating while connected): clamped, `$NK <applied>`; else forwarded as before (above 32 A answered by the relay, the simulator stops there) |
| `$SC <n> M` | writes the hardware maximum once (6 to 80), lowers the current above it, never raises; `$OK\|$NK <hardware maximum>` |
| `$SL 1\|2` (`A`) | ends the automatic detection (flag 0x0020), puts 120 or 240 V back and applies the kept maximum of the level, even while hot (`A`: the detection back) |
| `$FF F 0\|1` | flag 0x0200. With the test on and `selftest fail`, the next start shows state 0x09 until a start where one of the two changed |
| `$GA`, `$SA <scale> <offset>` | answered here: two 16-bit values, unchecked |
| `$S0 0\|1` | sets (`0`, monochrome) or clears flag 0x0100 |
| `$FC` | the three counts to 0, and the total of `$GU` counts from 0 again (the session energy stays) |
| `$FF G 0\|1`, `$FF R 0\|1` | flags 0x0008, 0x0010: as the self-test, with `ground fail` (state 0x07) or `stuck-relay on` (0x08) |
| `$FF P 0\|1` | flag 0x0040, at once. Detection on, a plug-in reads `cable`: a rating lowers the current and the fourth field of `$GC`; `none` is state 0x10 and `short` 0x0F until the vehicle leaves or a `$FS`; the `$GG` current is 0 |

A start that shows a fault (ground, stuck relay or self-test failed, or `cable short` with the detection on) never reaches the main loop: after
`$AB` comes an `$AT` with the fault, `$GS` has no vehicle flag, `$SB` is refused, `$FS` makes the state read 0xFE and
then `$FE` 0x00. `$FF P 0` ends the short-circuit one (the relay then sends `$FE` to the simulator); only a `reboot`
ends the three others.

A deaf controller (between `$FR` and `$AB` with `fr-real on`, or `overheat slow`) keeps what arrives in a 63-byte buffer,
loses the rest, and reads it when it listens again. An overheating (`$FF T`, flag 0x0400) is looked at once the start is over (not while boot
locked): 0x0A, flag 0x0002, `$SB` refused, `$GG` current 0, `$GP` 75.0 °C, an `$AT` at `overheat on|off`.

**Hot controller** (`hot half`, `hot quarter`, `hot off`; change `m3-controller-health`, facts F2 to F5). Going hot lowers
the current to a half or a quarter of the maximum (32 A: 16 or 8 A; 6 A at least), even when the ESP asked for less, and
`hot off` puts it back to the maximum. Each change sends `$SC <n> V` to the simulator and `$AT` to the ESP. While hot, a
`$SC` above the current applied is answered `$NK <applied>` and not forwarded; one at or below it is forwarded (a lower one
is followed by an `$AT`); the `$GP` ambient sensors read 66.0 (half) or 69.0 °C (quarter); `$GC` field 3, `$GE` field 1 and
`$AT` carry the current applied. It does not wait for a charge (the controller throttles only while charging), and a
`reboot` or `$FR` ends it.

**Display** (change `m4-controller-display`, fact F17). `$F0`, `$FP` and `$FB` are read from the raw command as the
controller's tokenizer does: every space ends a word and `$FP` puts the spaces of its text back. A command of more than
10 words, the command and the sequence id included, is answered `$NK` without sequence id.

| Command | Reply / effect |
|---|---|
| `$F0 0` | `$OK`, the other side writes the display (`screen`: `writer` `nova`) |
| `$F0 1` | `$OK`, the controller writes it again: its text replaces what was written, no colour |
| `$FP <column> <row> <text>` | `$OK`, the text is written from that column, cut at 16; `$NK` without text, out of the screen, in a fault that blocks the main loop (stuck relay found while running) or with `lcd-build off` |
| `$FB <0-7>` | `$OK`, the backlight colour; `$NK` with `lcd-build off` |

A `reboot` or `$FR` gives the display back to the controller. The relay has no model of the controller's own screen, of
its fonts, of its menu or of what it draws by itself over the text (a fault): a test on the relay proves what was sent,
not what a driver reads on a controller (L3).

Differences from the real controller: an installer write sends no `$AT` of its own; a self-test failing just before a charge is not emulated, nor a ground fault in the main loop, nor the 3 s a `$FR` waits with the relay on (`fr-delay`), nor the 1.5 s per disabled check at a start (`fr-delay`), nor an `$AT` for a current changed by `level` or `maximum`; the boot lock only changes the reported state (`state`: `locked`,
`lock_flag`) and holds back the temperature check: the simulator is not told to stop charging, so ending the wait does
not wake or start anything there; `$SV` is rejected unless it is one integer.

## Frame log

One line per frame: `<monotonic ms since start> <ESP→EVSE|EVSE→ESP> <forwarded|injected|dropped> <escaped bytes>`
(`\r`, `\n`, `\\`, `\xHH`; `swallowed` = simulator reply to a relay-originated command; `answered` = an ESP command the
`--augment` emulation answers itself, logged before its `injected` reply), plus `EVENT ...` lines for connects, disconnects and cuts.

## Tests

```sh
cd tools/nova-rapi-relay
/usr/bin/python3 -m venv .venv && .venv/bin/pip install pytest
.venv/bin/pytest -q
```

Tests are named after the scenarios of `openspec/changes/m0-foundations/specs/rapi-test-relay/spec.md`.

## Verify against the real simulator

Run from `tools/nova-rapi-relay`; needs Docker and the venv above (or any python3 >= 3.11).

```sh
# 1. controller simulator (TCP RAPI on 8023)
docker run -d --rm --name nova-evse-sim -p 127.0.0.1:8023:8023 -p 127.0.0.1:8080:8080 \
  -e SERIAL_MODE=tcp ghcr.io/jeremypoulter/openevse_emulator:latest
sleep 4

# 2. fake ESP endpoint (TCP server on :5556; sends $GV and $GS, prints the replies, exits 0 on success)
.venv/bin/python examples/fake_esp.py 5556 &
ESP_PID=$!
sleep 0.5

# 3. relay (add --strict to try strict framing)
.venv/bin/python -m nova_rapi_relay --esp 127.0.0.1:5556 --evse 127.0.0.1:8023 \
  --control 127.0.0.1:5558 --log relay.log &
RELAY_PID=$!

wait $ESP_PID; echo "fake ESP exit: $?"
kill $RELAY_PID
cat relay.log

# 4. cleanup
docker stop nova-evse-sim   # --rm removes it
```
