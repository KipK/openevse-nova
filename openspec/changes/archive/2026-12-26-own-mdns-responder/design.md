# Design

## Context

See proposal.md for motivation and sizes. The starting point is the probe, `9b8475e4` on `probe/mdns-responder-size` (from `21af94e7`): `crates/api/src/mdns.rs` and `firmware/esp32/src/mdns.rs`. It is complete, but its socket part has never run.

What `edge-mdns` 0.9.0 does with Nova's host and service, read in its source and compared with the probe by a host test on 20,000 random packets:

| Behaviour | Fact |
|---|---|
| Names answered | host, service instance, `_http._tcp.local`, `_services._dns-sd._udp.local`; the question's type is not read |
| Extra records | SRV, TXT and A with a service answer, A with an SRV |
| Query from a port other than 5353 | answered to the sender, with the identifier and the questions, without the cache-flush bit |
| Random delay | the code exists, but the handler Nova uses always asks for none (`src/lib.rs:1038,1087,1090`) |
| Known answers, unicast-response bit | not read |
| Announcement | once per start of the responder, so once per address |
| Two units with one name | not detected |

The comments of today's `firmware/esp32/src/mdns.rs` about a 20 to 120 ms delay and repeated announcements are therefore wrong.

## Goals / Non-Goals

**Goals:** the same packets on the network, for less flash; protocol code that is tested on a PC.

**Non-Goals:** a general mDNS library; several services or hosts; closing the gaps listed in the proposal.

## Decisions

### D1. The answers are in `crates/api`, the socket in the firmware

`api::mdns` turns the bytes of a query and its source port into the bytes of a reply and its destination. It is `no_std`, does not allocate and has no socket. It stands next to `captive`, which answers DNS for the access point in the same way.

### D2. Five fixed records, four types

One table holds the five records (A, SRV, TXT, two PTR), and a reply is a set of rows from it. That is the source of the gain: nothing is decoded but names, and no code is generic over record types.

### D3. Own reading of names, not smoltcp's

smoltcp's DNS reader refuses the two mDNS markers in the class field, so only its name reader could serve. The probe reads names in about 40 lines. A compression pointer must lead before everything read so far, which excludes loops.

### D4. A question selects by name only

As today. An AAAA question for the host gets its A record: the asker learns the address, and no longer waits for an IPv6 answer that never comes.

### D5. The task checks the address before every reply

One UDP socket on the station stack, 1 KiB each to receive, send and build a reply. The task compares the station address at least every 1000 ms and before each reply. On a change it closes the socket, which drops the queued packets, then binds and announces again.

The wait for an address is a poll every 1000 ms, not `wait_config_up`: that shares one waker with `wait_link_down` (`wifi/join_run.rs:297`), and the two can wake each other in a loop while there is a link but no address.

### D6. A send has 2000 ms, then the socket starts again

smoltcp never gives up on a packet for a neighbour that does not answer ARP: it tries every second and keeps the packet at the head of the queue (0.13.1, `storage/packet_buffer.rs:196`). A device that asks from another port than 5353 and leaves, or a forged address on the local network, would hold back every later reply, and once the queue is full the task itself.

So each reply is sent and flushed under one timeout of 2000 ms. When it passes, the task closes the socket, which drops the packet, then binds and announces again. The worst wait of another device stays under 5 s. A forger can cause one announcement per 2 s at most.

### D7. Hop limit 255

RFC 6762 section 11 recommends an IP TTL of 255; `edge-nal-embassy` leaves smoltcp's 64. It is one call on the socket, kept across a close.

### D8. Reference packets are kept as test data

The replies of `edge-mdns` to a few typical queries go into the host tests as bytes. The comparison with the library itself is run once more on the final code, and not kept: it would bring the dependency back into the tree.

## Failure modes

| Case | Behaviour |
|---|---|
| No station address, Wi-Fi lost | Nothing is sent; the announcement is made again when an address comes back. A loss shorter than the 1000 ms poll, with the same address after it, is not seen (as today) |
| Address changed between two checks | Checked again before each reply: the old address is not sent |
| Malformed, looping, truncated or oversized packet | No reply; the next packet is handled |
| Response from another unit | Ignored, so two units cannot answer each other |
| Burst of queries | One reply at most per query, handled in turn; the socket keeps 4 packets, 1 KiB in all, and drops the rest |
| Reply refused by the socket | One warning in the log, and the task goes on |
| Asker gone, or a forged address | Given up after 2000 ms, socket started again (D6) |
| Socket cannot be opened | Warning, new attempt after 5 s |
| Restart of Nova | The hostname is read again, then announced with the address |

The task runs on core 0 and only waits on the socket and timers. It does not touch RAPI or the control turn.

## Risks / Trade-offs

- [Nova owns protocol code] → small, pure and tested with random packets; the reference packets of D8 catch an unwanted change.
- [A client reads the replies in another way than the tests do] → the multicast replies are the same bytes as today; hardware check with Android, Linux and Windows. No Apple device is on the bench: the check goes to `v1-real-charger-validation` group 5.
- [A sender can forge its address and make Nova answer someone else, with up to about 4 times the bytes] → as today, and only from the local network.
- [The gain is smaller on the final code] → measured again; below 20,000 B the change is dropped and `edge-mdns` stays.

## Migration Plan

An ordinary OTA update; nothing stored changes. Rollback: the previous image.
