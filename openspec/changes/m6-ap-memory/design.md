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
| E8 | Leaving access point mode gives about 6,800 B back by itself: the radio's own buffers | `m2-phases-energy-meter`, A16, L2 |
| E7 | Free heap with MQTT: 81,892 B with no page, 68,560 B with two streams, 64,104 B at the lowest | `m3-vehicle-data`, test charger, 2026-12-26 |

## Decisions

### D1. One small task per service, one heap block each

Each of the three HTTP tasks and the DHCP/DNS task keeps its static slot, reduced to a loop: wait for the access point, take a block, run the service in it, free it. The blocks are separate, 3,864 B for each connection and 5,304 B for DHCP and DNS, so a fragmented heap can still give them.

The tasks read `AP_RUNNING` every 250 ms. `wifi.rs`, its only writer, does not change, and there is no wake to lose: four tasks on one `Signal` would evict each other's waker, a bug met before (`net.rs`, module text).

### D2. A service ends only between two clients

HTTP: `serve` waits for a client or for the access point to go off, and ends only there. A request in progress is never dropped by this change: it ends by itself, or by the existing limits of its handler (5 s to read a request, 4 s for a write, 5 s between two states of an event stream, 10 s without a byte of an upload). The block is freed then. So no handler, upload hold or event stream has to survive a cancellation that it does not know today.

DHCP and DNS hold nothing between two packets: their future is dropped at once.

If the access point comes back before a service has ended, the service goes on with the same block.

### D3. No memory is kept for it

The services take their blocks down to `HEAP_FLOOR_BYTES`, 32,768 B, like every other allocation that may be refused: below it the radio and the control turn are at risk, and their failed allocations reset the unit. A refusal is tried again every 250 ms while the access point is on, with one warning in the log. DHCP and DNS take theirs first and HTTP waits for it: a phone without an address could not use the page, and D3b would count that page as served.

Nothing more is needed, because the access point and the pages of the station hardly ever need memory together (owner, 2026-12-31):

- no network stored: the station has no client;
- network lost: the access point starts after 60 s. The limits of D2 have ended every connection of the station by then, within about 20 s, but for one: the download of an update (`m6-github-update`) waits for the network with its memory, up to 300 s in all. The addresses still fit beside it, the page may have to wait for its end, and is tried again every 250 ms. The 45 s limit of the TCP socket must not be counted on here: with the link down, the network stack does not run it;
- after a join: the access point was there first, and holds its blocks;
- button window: the only case where pages may be open beside it. The heap has room for both (E7, plus what this change frees), and if it is short the services start as soon as a page is closed.

*Rejected*: HTTP clients that leave the room of the four blocks while the access point is off (first version of this change). It refused memory to an update or an encrypted connection at all times, for the button window alone. Also rejected: a lower limit for the access point (its own requests are refused under 32,768 B anyway, and it would eat the reserve of the radio); one connection kept static; one session task that owns the network stack too, as in the branch `m2-ap-heap-on-demand` (shelved by the owner on 2026-12-19 until needed): it frees 3,920 B more but asks for a block of about 20 KB or a stack rebuilt at each start.

### D3b. An update is confirmed only by an access point that serves

Today any listening HTTP task and a running access point are enough to confirm a new image. The services of the access point could now be missing. While no station connection has succeeded since the start, the confirmation asks for one of **its** connections to be listening.

### D4. The heap grows by what leaves the static RAM

`MAIN_BYTES` takes the bytes back, and the main stack keeps its present margin, on both chips. Expected: about 15,000 B more static heap, plus 2.1 KB of DNS state no longer held, minus the slots that stay.

## Failure modes

| Step | Event | Result |
|---|---|---|
| Access point starts | Memory short | DHCP and DNS first, then the connections that fit; the missing ones are tried again every 250 ms |
| | Radio refuses the access point | `AP_RUNNING` stays off, nothing is taken |
| | New image, services missing | The image is not confirmed (D3b): the previous one comes back |
| Access point runs | Phone leaves, comes back | As today |
| Access point stops | A request in progress | Ends by itself or by its limits, then the memory is freed |
| | A firmware upload through it | Same rule: it ends or times out as today |
| | It starts again at once | Services still there go on; the others start |
| Repeated starts and stops | Fragmentation | Blocks of at most 5.3 KB; checked by 10 cycles |
| Any | Restart or power cut | Nothing is stored |

## Risks

- **An access point without a page.** Covered by L2 tests on each way in (no network stored, network lost, button window, kept after a join) and by an L3 check with a phone.
