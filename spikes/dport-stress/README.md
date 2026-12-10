# spikes/dport-stress: ESP32 errata CPU-3.10 stress image (L3, bench only)

Errata CPU-3.10 (ESP32 v0.0, v1.0, v1.1; fixed in v3.0): while one CPU reads 0x3FF0_0000..0x3FF1_EFFF
(DPORT), a read of 0x3FF4_0000..0x3FF7_FFFF (timers, UARTs, RTC, Wi-Fi MAC) by the other CPU may return wrong
data. esp-hal 1.2.3 and 1.3.0 read DPORT without the ESP-IDF workaround on every interrupt dispatch and context
switch, and do not support revisions below v3.0. This image measures what that does on a given board. It is not
Nova: it runs Nova's load pattern and counts corrupted reads. Never in CI, never on the production EmonEVSE.

## What it runs

- core 0: Wi-Fi station (credentials from `.local/bench.env` at build time), DHCP, an HTTP server on port 80, a
  100 us timer loop, the console on GPIO16 (UART2 TX, 115200 Bd).
- core 1 (`dual`) or core 0 (`single`): UART1 RX on GPIO3, listen only (no TX pin). GPIO1 is held high (UART idle)
  from right after `esp_hal::init`.
- both running cores: the probe, then a 50 us timer wait, in a loop (as esp-hal issue #6922's reproducer):
  - `const_bad`: reads of three registers that never change (TIMG0, RTC_CNTL, APB_CTRL `DATE`) that differ from
    the boot value (read while one CPU ran). Each one is a corrupted read: the errata itself.
  - `t1 back/stale/off`: TIMG1 timer 0, which nothing else uses, at 1 MHz, read twice 20 us apart (CPU cycle
    count) with interrupts off: went backwards, did not move, or moved by more than 20 +/- 50 us.
  - `inst back/stale/jump`: the same with esp-hal's `Instant::now()` (the clock embassy-time uses), jump = more
    than 1 s. It also counts esp-hal #6488 (torn LACT read when the other core latches at the same moment, fixed
    in esp-hal 1.3.0, not in the 1.2.3 Nova pins), so it is the symptom, and `const`/`t1` are the evidence.

Every 10 s the console prints:

```
dport-stress mode=dual rev=v1.0 up=600s wifi=up ip=192.168.1.42 ticks=5712345 uart1_rx=0/0err
  core0 iter=31250000 const_bad=0 (last 0x00000000@0x00000000) t1 back/stale/off=0/0/0 inst back/stale/jump=0/0/0
  core1 iter=31250000 const_bad=0 (last 0x00000000@0x00000000) t1 back/stale/off=0/0/0 inst back/stale/jump=0/0/0
```

`GET http://<ip>/` returns the same text. A panic prints `PANIC: ...` on the console and resets (the boot line
`dport-stress ... reset ...` then appears again and `up` restarts from 0).

`POST http://<ip>/update` with the raw app `.bin` as the body (`curl --data-binary @<app>.bin -H 'Content-Type:
application/octet-stream' http://<ip>/update`) writes it to the other OTA slot, selects it (state `Valid`) and resets,
so runs chain without USB: upstream `/update` -> (a) -> (b) -> the Nova test image. In `dual` the APP CPU is first
stopped in IRAM with interrupts off, because the esp-storage auto-park alone stalls it at any instruction, possibly
inside a critical section: the first version of this endpoint hung the bench board that way on 2026-12-10 (dual,
v1.0). Both endpoints were used on hardware on 2026-12-10: `single` -> Nova test image (v1.0), fixed `dual` -> `single`
(v3.0), one run each.

## Build (agent or owner)

```sh
spikes/dport-stress/build.sh dual   <out dir>   # (a) both cores, no guard
spikes/dport-stress/build.sh single <out dir>   # (b) APP CPU never started (Nova's layout on v1.x)
#   --no-wifi: no credentials, radio idle; `emu`: esp-emu boot check only, NEVER flashed
```

The Wi-Fi SSID and password are compiled in: the output files are mode 600; never commit or share them.

## Owner procedure (L3)

Board: the 4 MB WiFi v1 bench board (ESP32 v1.0). Optional control run on the 16 MB test board (ESP32 v3.0).

1. Disconnect the controller for runs (a) to (c), or at least its RX line (the ESP32's GPIO1), and keep it
   disconnected while flashing (the USB bridge shares GPIO1/3 with RAPI). The ROM and the bootloader print on
   GPIO1 at every boot, and until the image holds GPIO1 high (the first thing it does after `esp_hal::init`) the
   pin is still U0TXD, where the radio blobs' `ets_printf` writes. A controller that sees those bytes could take
   them for commands; this image is not tested to keep them off the line.
2. Back up the flash once: `espflash read-flash --chip esp32 0 0x400000 backup-4mb.bin`.
3. Connect a USB-serial adapter RX to GPIO16 (and GND) at 115200 Bd and log it to a file.
4. Run (a): `espflash write-bin --chip esp32 0x0 dport-stress-dual.merged.bin`, reset, wait for `wifi=up` and an
   `ip=`. From a PC on the same network, keep traffic going for the whole run:
   `while true; do curl -s -m 2 http://<ip>/ >/dev/null; done` and `ping -i 0.2 <ip>`.
   Let it run at least 10 minutes (15 is better), then save `curl http://<ip>/` and the console log.
5. Run (b): the same with `dport-stress-single.merged.bin`, same duration and traffic.
6. Optional control (c): image (a) on the 16 MB v3.0 board, 10 minutes, same traffic.
7. Restore: `espflash write-bin --chip esp32 0x0 backup-4mb.bin`.

If Wi-Fi does not join, use the `-nowifi` images (the radio still starts) and skip the traffic; say so.

## Results (2026-12-10, `m1-firmware-integration` task 1.8)

- (a) v1.0 `dual`, 999 s: core 1 `const_bad` 14,399, `inst` back 1,381. The errata is reproduced.
- (b) v1.0 `single`, 924 s: `const_bad` 0 and `inst` 0/0/0.
- (c) v3.0 `dual`, 932 s: `const_bad` 0 and `inst` 0/0/0 on both cores.
- `t1` counts appear in every run, including `single` on v3.0. They are a probe artefact, so they are not evidence; read
  `const_bad` and `inst` only.

## What counts as a result

| Run | Pass |
|---|---|
| (b) single, v1.0 | `const_bad=0`, `t1 0/0/0`, `inst 0/0/0` on core 0 for >= 10 min with traffic; `up` never restarts; no `PANIC`; HTTP answers to the end |
| (a) dual, v1.0 | this run is the experiment: `const_bad > 0` or `t1` counts > 0 show the errata on this board. All zero after >= 10 min means "not reproduced under this load", not "safe" |
| (c) dual, v3.0 | `const_bad=0` and `t1 0/0/0` (shows the probe has no false positives with both cores); `inst` counts there are esp-hal #6488, not the errata |

Report back: the boot line (revision), the last report of each run, the run length, and any `PANIC` line.
