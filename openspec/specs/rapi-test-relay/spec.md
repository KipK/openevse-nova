# rapi-test-relay Specification

## Purpose

Defines the development and CI relay that connects the emulated ESP32 UART to the simulated OpenEVSE controller. It makes the transport observable and lets tests inject the faults that neither emulator can produce.

## Requirements

### Requirement: Bidirectional bridging between two TCP servers
The relay SHALL connect as a TCP client to both the firmware-side UART endpoint and the controller-simulator endpoint, and forward bytes in both directions. When either side disconnects, it SHALL keep retrying until both are connected again.

#### Scenario: Normal forwarding
- **WHEN** both endpoints are reachable and the firmware sends `$GV :01^XX\r`
- **THEN** the simulator receives the same bytes, and its reply reaches the firmware side

#### Scenario: Simulator restarts
- **WHEN** the simulator endpoint closes its connection and comes back 3 s later
- **THEN** the relay reconnects without operator action and forwarding resumes, and the gap is recorded in the frame log

### Requirement: Frame log
The relay SHALL log every forwarded or injected line with a monotonic timestamp in ms, its direction, an injected-or-forwarded marker, and the exact bytes, non-printables escaped.

#### Scenario: Log a round-trip
- **WHEN** a command and its response pass through the relay
- **THEN** the log has two entries in order, with direction ESP→EVSE then EVSE→ESP, and both timestamps

### Requirement: Fault injection control
The relay SHALL expose a local control interface, bound to 127.0.0.1 only, through which a test can schedule these faults:
- drop the next N responses;
- delay responses by D ms;
- corrupt the checksum of the next response;
- inject an arbitrary line toward either side;
- send raw garbage bytes;
- cut the link for S seconds.

#### Scenario: Response timeout
- **WHEN** a test requests "drop next 1 response" and the firmware sends `$GS :05^XX`
- **THEN** the simulator's reply is not forwarded and the log marks it as dropped

#### Scenario: Link cut
- **WHEN** a test requests "cut link for 10 s"
- **THEN** no bytes pass in either direction for 10 s (±100 ms), after which forwarding resumes

#### Scenario: Injected controller reboot
- **WHEN** a test injects `$AB 00 9.0.0.core` toward the firmware side
- **THEN** the firmware side receives that line with a valid checksum computed by the relay, terminated by CR

### Requirement: Real-controller framing emulation
When strict mode is on, the relay SHALL make the simulator's traffic look like a real controller's:
- strip the `:SS` sequence id before forwarding a command, and append it back to the matching response;
- recompute checksums;
- convert line endings to CR only;
- drop, without forwarding a response, any command longer than 31 bytes.

#### Scenario: Sequence id echoed
- **WHEN** strict mode is on and the firmware sends `$GS :07^XX`
- **THEN** the simulator receives `$GS` without a sequence id
- **AND** the firmware receives the reply with `:07` and a valid checksum

#### Scenario: Over-long command silently dropped
- **WHEN** strict mode is on and the firmware sends a 35-byte command
- **THEN** the command is not forwarded and no response is returned, which matches the AVR controller
