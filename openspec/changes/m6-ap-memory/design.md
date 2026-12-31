# Design

## Facts

| # | Fact | Evidence |
|---|---|---|
| E1 | Static RAM of the access point's services: HTTP tasks 11,760 B (3 × 3,920), DHCP task 1,624 B, DHCP buffers 1,608 B | symbols of a `test esp32` image of 2026-12-30 |
| E2 | On the heap for good: DNS state, about 2.1 KB; socket table, 3,920 B | `ap_dhcp.rs`, `dns_state`; `net.rs`, `ap_stack` |
| E3 | The access point is off in normal use: `Radio::StationOnly` once the station is connected | `config/src/wifi.rs`; spec `network`, "Provisioning access point starts when the station cannot" |
| E4 | It can run beside a connected station: board button window, phone still associated after a join | same |
| E5 | An HTTP connection waits in `accept` between two clients. Its request buffer is already taken from the heap per connection | `http.rs`, `serve` |
| E6 | `try_box_with` takes a block or gives the arguments back, and never reaches the allocation error handler | `http.rs` |
| E7 | Free heap with MQTT: 81,892 B with no page, 68,560 B with two streams, 64,104 B at the lowest | `m3-vehicle-data`, test charger, 2026-12-26 |

## Decisions

### D1. One small task per service, one heap block each

Each of the three HTTP tasks and the DHCP/DNS task keeps its static slot, reduced to a loop: wait for the access point, take a block, run the service in it, free it. The blocks are separate, so the largest is about 4 KB and a fragmented heap can still give it.

`wifi.rs` publishes on or off when the radio change has succeeded, as `AP_RUNNING` today, now with a wake.

### D2. A service ends only between two clients

HTTP: `serve` ends when the access point is off **and** the connection waits in `accept`. A request in progress is never dropped by this change: it ends by itself or by its existing 45 s limit, and the block is freed then. So no handler, upload hold or event stream has to survive a cancellation that it does not know today.

DHCP and DNS hold nothing between two packets: their future is dropped at once.

If the access point comes back before a service has ended, the service goes on with the same block.

### D3. Short of memory

The block is asked for with a floor of 24,576 B, below the 32,768 B of the HTTP buffers: the way back into the charger comes before one more page. A refusal is tried again every 250 ms while the access point is on, with one warning in the log.

In the common case the station is lost, so the pages and the MQTT session of the station are gone and the memory is there. Beside a connected station (E4), about 60 KB are free at the lowest measured, for 17 KB.

*Rejected*: keeping one connection static (3,920 B lost for a case that E7 does not show); asking MQTT to give up its memory (more states, same reason).

### D4. The heap grows by what leaves the static RAM

`MAIN_BYTES` takes the bytes back, and the main stack keeps its present margin. Expected: about 15,000 B more static heap, plus 2.1 KB of DNS state no longer held, minus the slots that stay.

## Failure modes

| Step | Event | Result |
|---|---|---|
| Access point starts | Memory short | The other services run, the missing one is tried again every 250 ms |
| | Radio refuses the access point | Nothing is published, nothing is taken |
| Access point runs | Phone leaves, comes back | As today |
| Access point stops | A request in progress | Ends by itself or after 45 s, then the memory is freed |
| | A firmware upload through it | Same rule: it ends or times out as today |
| | It starts again at once | Services still there go on; the others start |
| Repeated starts and stops | Fragmentation | Blocks of at most 4 KB; checked by 50 cycles |
| Any | Restart or power cut | Nothing is stored |

## Risks

- **A task that waits for the wrong signal** would leave an access point without a page. Covered by L2 tests on each way in (no network stored, network lost, button window, join) and by an L3 check with a phone.
