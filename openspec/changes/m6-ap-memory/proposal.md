# Proposal

## Why

The services of the provisioning access point (three HTTP connections, DHCP, DNS) keep about 17 KB of RAM at all times, while the access point only runs for the first setup, when the Wi-Fi network is lost, or on request from the board. An encrypted MQTT session needs that memory.

## What Changes

- These services take their memory from the heap when the access point starts, and give it back when it stops.
- While it runs, nothing changes for the user: same address, same page, same number of connections.
- That memory stays kept for it: HTTP clients cannot take it. If it is short all the same, Nova tries again until the access point is served.
- A new firmware that is reached only through the access point is confirmed only if the access point serves its page.

## Capabilities

### Modified Capabilities

- `firmware-runtime`: memory of the access point's services.
- `firmware-update`: confirmation of a new image reached by its access point only.

## Impact

`firmware/esp32`: `http.rs`, `ap_dhcp.rs`, `events.rs`, `validity.rs`, `heap.rs`. No change of API, storage or page. No new dependency. Comes before `m6-tls-client`.

## Safety impact

No RAPI, current or authorization code changes. The access point is the way back into a charger that lost its network, so it must never stay without its page: this is what the design protects first.

## Out of scope

- The socket table of the access point (3,920 B), which the network stack keeps for good.
- The console and mDNS buffers in RTC memory, and fewer Wi-Fi buffers: other ways to gain RAM, only if a measurement asks for them.
