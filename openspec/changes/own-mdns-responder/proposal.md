# Proposal

## Why

The mDNS library costs over 30 KB of the release image to announce one name and one service: it decodes and compares every DNS record type, and no option turns that off. A size probe shows that a responder for the four record types Nova uses gives most of it back.

Measured on `release esp32`, probe `9b8475e4` on branch `probe/mdns-responder-size`, build and host tests only [L1]:

| | Image (B) | Headroom (B) | Static RAM (B) |
|---|---:|---:|---:|
| `21af94e7`, with `edge-mdns` | 1,340,016 | 82,848 | 162,604 |
| With Nova's own responder | 1,306,160 | 116,704 | 160,652 |
| Gain | **33,856** | | 1,952 |

## What Changes

- Nova answers mDNS with its own code: a pure part in the `api` crate, tested on a PC, and the socket in the firmware. `edge-mdns` leaves the firmware.
- What is sent on the network stays the same: same names, records, record TTL (60 s) and announcement when the address is obtained or changes. Two differences: packets leave with an IP hop limit of 255, as RFC 6762 recommends, instead of 64; and a reply to a simple resolver has the same records, written up to 34 B longer.
- A device that asks and then leaves the network can no longer hold back Nova's other answers.
- The spec says what Nova relied on the library for: service discovery, the change of address, and malformed or foreign packets.

## Out of scope

- mDNS rules that `edge-mdns` does not follow either, as set up in Nova: the random delay before a shared answer, silence when the asker already knows the answer, a direct answer when it is asked for, and the detection of two units with the same name. Nothing shows that they cause a problem; each would be a change of its own.
- The DNS answers of the access point (`edge-captive`), and the lookup of the MQTT and time servers.
- mDNS names (`.local`) for the MQTT broker.
- IPv6.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `network`: "mDNS announces the hostname" gains the scenarios for service discovery, a change of address, and malformed packets.

## Impact

- `crates/api`: new module `mdns`, with its tests.
- `firmware/esp32/src/mdns.rs`: rewritten on embassy-net's UDP socket. `edge-mdns` removed from `Cargo.toml`; `edge-nal-embassy` stays for the access point's DHCP server.
- `README.md` and code comments that name `edge-mdns`.
- Nova then maintains this protocol code itself (about 360 lines).
- No change to the API, stored settings, RAPI, charging current or authorization.
