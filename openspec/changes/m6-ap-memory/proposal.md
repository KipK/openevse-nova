# Proposal

## Why

The services of the provisioning access point (three HTTP connections, DHCP, DNS) keep about 17 KB of RAM at all times, while the access point only runs for the first setup, when the Wi-Fi network is lost, or on request from the board. An encrypted MQTT session needs that memory.

## What Changes

- These services take their memory from the heap when the access point starts, and give it back when it stops.
- While it runs, nothing changes for the user: same address, same page, same number of connections.
- If the memory is short when it starts, Nova tries again until it is served.

## Capabilities

### Modified Capabilities

- `firmware-runtime`: memory of the access point's services.

## Impact

`firmware/esp32`: `http.rs`, `ap_dhcp.rs`, `net.rs`, `wifi.rs`, `heap.rs`. No change of API, storage or page. No new dependency. Comes before `m6-tls-client`.

## Safety impact

No RAPI, current or authorization code changes. The access point is the way back into a charger that lost its network, so it must never stay without its page: this is what the design protects first.

## Out of scope

- The socket table of the access point (3,920 B), which the network stack keeps for good.
- The console and mDNS buffers in RTC memory, and fewer Wi-Fi buffers: other ways to gain RAM, only if a measurement asks for them.
