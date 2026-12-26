## Context

M4 item 7 of the plan. Nothing in the firmware uses the LEDs or GPIO17 on hardware.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | On `openevse_wifi_v1`, WS2812 LEDs on GPIO17; upstream drives 14 | upstream `platformio.ini` |
| F2 | They keep their colour while powered, through a reset of the ESP32 | WS2812 behaviour, plan M4 |
| F3 | 14 LEDs are 336 bits, about 0.42 ms | computed |
| F4 | esp-hal 1.3.0, already used, has an RMT driver (`unstable`) with a transmit call and several memory blocks per channel | `rmt.rs` |
| F5 | Emulator images use GPIO17 for RAPI | `board.rs` |

## Decisions

### D1 Our own small driver on the RMT
One pulse code per bit, no new crate. The RMT keeps the timing by itself. If the whole frame fits the channel's memory, no interrupt has to refill it, so Wi-Fi and flash writes cannot disturb the colours. The probe settles it.

### D2 Logic apart from the driver
A pure function: state, network, settings and time give a colour and a brightness. Tested on the host. The firmware task only renders.

### D3 On the network core, on change
The task reads the published snapshot, like the API. It sends a frame only when the output changes: no permanent animation, blinking is two changes per period.

### D4 Same colours as the controller's display
Someone in front of the charger must not read two meanings. Violet for every pause is simpler than upstream, which uses teal for a pause with a vehicle.

### D5 Compiled for the hardware target only
F5: emulator images have no LED driver, only the logic.

## Failure modes

| Failure | Result |
|---|---|
| Snapshot stale, control core stalled | white |
| Panic | the last colour stays until the restart, then the test runs |
| Task blocked | the last colour stays; nothing else waits for this task |
| Settings unreadable | defaults |

## Risks / Trade-offs

- [Colour wrong for a moment after a crash] → a few seconds, until the watchdog restarts Nova.
- [Image size] → measured by the probe before the rest is written.
