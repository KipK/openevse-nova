# firmware-runtime Specification

## Purpose

Defines how the Nova firmware image runs the charging core next to the network services: control isolated from network load, bounded command and state paths between them, supervision and restart, image validity under the existing bootloader, test-only hooks, and the flash and RAM budgets of the 4 MB board.

## Requirements

### Requirement: Control is isolated from network load
The RAPI link and the charging core SHALL run on a processor core of their own (a thread of their own in the single-core layout below), and SHALL never wait on network I/O, on configuration storage, or on a lock that another task holds across a suspension point. HTTP, WebSocket, Wi-Fi, DHCP, mDNS, SNTP, PIN hashing and storage SHALL run on the other core (the same core, at lower or equal priority, in the single-core layout).

#### Scenario: HTTP flood during a charge
- **WHEN** a charge runs and clients send 20 HTTP requests per second plus 3 WebSocket sessions for 5 minutes
- **THEN** the worst gap between two consecutive RAPI frames stays below the link reply timeout (2000 ms) and no heartbeat pulse is missed

#### Scenario: Station reconnect during a charge
- **WHEN** the Wi-Fi station loses its access point and reconnects during a charge
- **THEN** the worst gap between two consecutive RAPI frames stays below the link reply timeout and the charge continues

### Requirement: Core layout follows the chip revision
The firmware SHALL choose its core layout at boot from the chip revision and log it. On ESP32 chips older than revision v3.0 (errata CPU-3.10: concurrent reads by the two CPUs can return wrong data) it SHALL NOT start the second core, and the RAPI link and the charging core SHALL run on the one core in a thread of their own at the highest scheduler priority, under the waiting rules of the isolation requirement.

#### Scenario: Dual-core layout on a chip without the errata
- **WHEN** the firmware boots on an ESP32 of revision v3.0 or later, or on an ESP32-S3
- **THEN** it starts the second core, runs the RAPI link and the charging core there, and logs the dual-core layout

#### Scenario: Single-core layout on a chip with the errata
- **WHEN** the firmware boots on an ESP32 of revision v1.0 or later and below v3.0 (v1.0, v1.1, and v2.x if met)
- **THEN** the second core is never started, the RAPI link and the charging core run on the first core in a thread at the highest scheduler priority, the single-core layout is logged, and the HTTP flood and station reconnect scenarios hold as in the dual-core layout

#### Scenario: Chip older than the minimum revision
- **WHEN** the image is started on an ESP32 of revision v0.0
- **THEN** it does not run: the bootloader refuses it on the minimum revision v1.0 in its header, and if started anyway the firmware stops at its first start-up check, before any driver or the radio is set up, and resets

### Requirement: A command answer never outlives its application
A user command SHALL be answered from the charging core's reply when it arrives within 1000 ms, as soon as it arrives. If it does not, the command SHALL be answered 504 `outcome_unknown` and SHALL never be applied afterwards. A full command channel or no free reply slot SHALL be answered 503 `busy` without queuing.

#### Scenario: Prompt reply
- **WHEN** the charging core is running and a user sends a pause command
- **THEN** the answer arrives as soon as the core has applied it, not after a fixed 1000 ms wait

#### Scenario: Stalled control loop
- **WHEN** the control loop is stalled for 3 s and a user sends a mode command meanwhile
- **THEN** the answer is 504 `outcome_unknown`, and once the loop resumes the mode is unchanged

#### Scenario: Cancelled requests
- **WHEN** 4 command requests are sent and their clients disconnect before the answers
- **THEN** a later command is accepted and answered normally

### Requirement: State is served from a bounded-age snapshot
The charging core SHALL publish a state snapshot at least every 500 ms and after every accepted command. HTTP and WebSocket handlers SHALL render only the latest published snapshot, at their own serve time, and SHALL poll every WebSocket session at least every 500 ms independently of the charging core, so that a stalled core shows as status `unknown` with stale measurements within the `local-api` bound.

#### Scenario: Stalled core seen by a WebSocket client
- **WHEN** a WebSocket client is connected and the control loop stalls
- **THEN** the client receives a state with status `unknown` and stale measurements within 2500 ms of the last published snapshot

### Requirement: Local resume is held during a factory reset
Once a factory reset has taken the command latch, and until the restart, a resume from the controller's front button SHALL be refused like any other command source and SHALL send no `$FE`; a button resume decided but not yet sent SHALL be cancelled. A press handled while the latch is being taken MAY still resume once, and a button the controller keeps for itself MAY resume inside the controller; in both cases the reset's own mode Off SHALL then pause the charge.

#### Scenario: Button press during a reset
- **WHEN** a factory reset has taken the latch and the front button is pressed afterwards, before the reset's mode Off is applied
- **THEN** no `$FE` is sent and the reset proceeds

#### Scenario: Button press racing the latch
- **WHEN** the front button press is handled while the latch is being taken
- **THEN** at most one `$FE` is sent, and the reset's mode Off sends `$FS` before any erase

### Requirement: Supervision restarts a hung or crashed firmware
The firmware SHALL restart itself after a panic, after the charging core has made no progress for 10 s, and after the network core has made no progress for 5 s. Storage operations, PIN hashing steps and test stalls of at most 8 s SHALL NOT trigger it.

#### Scenario: Control core hangs
- **WHEN** the control loop stops making progress for longer than 10 s
- **THEN** the firmware restarts within 15 s of the stall and the RAPI link resynchronises without assuming that charging stopped

#### Scenario: Panic
- **WHEN** any task panics
- **THEN** the firmware restarts without a power cycle

### Requirement: Restart does not lose a stored Off
A restart requested through the API or by a completed factory reset SHALL wait, at most 10000 ms after the request or after the holds below, until the configuration layer has seen the charging core's state as of the request, no configuration store (garbage collection included) is in flight, and no user-settings write is due. It SHALL happen after the HTTP response has been written or its write timed out. A command answered before the request SHALL be visible to the configuration layer by then.

#### Scenario: Installer restart during a settings write
- **WHEN** an installer requests a restart while a configuration record is being written
- **THEN** the restart happens after that write completes, and the record reads back whole after the restart

#### Scenario: Restart right after mode Off
- **WHEN** a user sets mode Off and an installer requests a restart 100 ms later, with flash writes succeeding
- **THEN** the unit restarts in mode Off

#### Scenario: Restart with a slow configuration task
- **WHEN** a user sets mode Off, the configuration task is delayed by 500 ms, and an installer requests a restart right after the Off was answered
- **THEN** the unit restarts in mode Off

#### Scenario: Restart after a completed factory reset
- **WHEN** a factory reset completes its erase with flash writes succeeding
- **THEN** the unit restarts once the configuration layer has seen the state as of the request, without waiting out the 10000 ms bound

#### Scenario: Restart with nothing to store
- **WHEN** an installer requests a restart with no write pending
- **THEN** the unit restarts within 1000 ms of the end of the answer

#### Scenario: Restart behind a slow store
- **WHEN** a store that takes 3300 ms has just begun, a user sets mode Off and an installer requests a restart right after the Off was answered, with flash writes succeeding
- **THEN** the unit restarts in mode Off

#### Scenario: Storage that fails
- **WHEN** a restart is requested while a change to mode Off is not stored and every flash write fails
- **THEN** the unit restarts 10000 ms after the request, with the values last stored

### Requirement: Restart does not cut a factory reset or the image mark
Before the wait above, a restart SHALL wait while a factory reset that it must not cut is running (pausing the charger, or answered or erasing and neither complete nor stalled), for at most 60 s from the start of that hold, after which it restarts without waiting for the reset. It SHALL also wait while the running image's `otadata` entry is being rewritten, from its erase through its read-back.

#### Scenario: Restart accepted mid-reset
- **WHEN** an installer requests a restart after a factory reset was answered and before its erase completed
- **THEN** the restart happens after the erase completed, and the unit comes back fresh

#### Scenario: Restart during the image mark
- **WHEN** an installer requests a restart while the running slot's `otadata` entry is between its erase and its write
- **THEN** the restart happens after the entry was written and read back, and the next boot finds the slot marked valid

### Requirement: The running image is marked valid after a healthy start
The firmware SHALL boot under the bootloader already on the unit and SHALL mark its own image valid once the charging core and the network tasks have made progress, the configuration has loaded with no unreadable record from a healthy or freshly formatted storage, no storage corruption has been found since, and the HTTP server listens, for 30 s. An image that never reaches that point SHALL NOT mark itself valid.

#### Scenario: First start after an OTA switch
- **WHEN** the unit boots Nova from an OTA slot marked pending verification
- **THEN** Nova marks the slot valid after 30 s of healthy running, so the next reboot keeps Nova

#### Scenario: Image that cannot read its configuration
- **WHEN** the image boots and finds an unreadable record or a corrupted storage map
- **THEN** it does not mark itself valid

### Requirement: Test hooks never ship
Hooks that exist only for tests (pausing the control loop on demand, the `/debug/log` route) SHALL be compiled only into images explicitly built as test or emulator images. Release images SHALL contain neither the hooks nor their routes (the debug console of change `m1-debug-console` is not a test hook), and a release-profile build that enables hooks without being marked a test or emulator image SHALL fail.

#### Scenario: Release build with hooks
- **WHEN** a release-profile image is built with the test-hook feature without being marked a test or emulator image, or with an emulator-only feature without being marked an emulator image
- **THEN** the build fails

#### Scenario: Hook route on a release image
- **WHEN** a client calls a test-hook route on a release image
- **THEN** the answer is 404 `not_found`

### Requirement: Emulator workarounds stay on the emulator
Workarounds that exist only for the emulator SHALL be compiled only into images explicitly built as emulator images, which are never flashed on hardware; any other build that enables one SHALL fail. An emulator image's console SHALL never emit text that parses as a RAPI command.

#### Scenario: Test image with an emulator workaround
- **WHEN** an image marked as a test image (the kind flashed on bench hardware) is built with an emulator-only feature
- **THEN** the build fails

#### Scenario: Emulator console carries a RAPI frame
- **WHEN** an emulator image logs a line containing a raw RAPI frame
- **THEN** the console output contains no `$` character

### Requirement: The image fits the 4 MB OTA slot with headroom
The release application image for the classic ESP32 SHALL be at most 1,572,864 bytes (80 % of the 1,966,080-byte OTA slot of the 4 MB partition table) with TLS, and at most 1,422,864 bytes without TLS, so that 150,000 bytes stay free for TLS. The build SHALL report the size and fail above the bound that applies. Free heap after every service has started, with an MQTT session connected, SHALL be at least 72 KB (73,728 bytes) on the classic ESP32.

#### Scenario: Oversized image
- **WHEN** a release build without TLS produces an application image larger than 1,422,864 bytes
- **THEN** the build fails and reports the size

#### Scenario: Release image within its bound
- **WHEN** a release build without TLS produces an application image of at most 1,422,864 bytes
- **THEN** the build succeeds and reports the size against the gate of 1,422,864 bytes

#### Scenario: Heap after start
- **WHEN** the firmware has started every service, joined the network and connected its MQTT session
- **THEN** the reported free heap is at least 72 KB (73,728 bytes)

### Requirement: Images that are never shipped have their own size gate
The build SHALL gate `test` and `emu` application images, which are never shipped and never carry TLS, at 1,572,864 bytes, and SHALL keep the release bound unchanged. Every image kind SHALL embed the same UI assets.

#### Scenario: Test image with the full UI
- **WHEN** a `test` image with the UI at its budget is between 1,422,864 and 1,572,864 bytes
- **THEN** the build succeeds and reports the size against 1,572,864 bytes

#### Scenario: Release image over its bound
- **WHEN** a release image without TLS is larger than 1,422,864 bytes
- **THEN** the build fails and reports the size

### Requirement: A restart stores the unsaved user settings
Before a restart that Nova makes, requested, unattended or after an update, an unsaved change of the user settings (mode, current limits, session limit, schedule) SHALL be due at once, whatever its delay or rate limit in normal use, while the storage can be written and at least 5000 ms of the restart's wait are left. The limit of that wait SHALL NOT change.

#### Scenario: Restart right after a new current limit
- **WHEN** a user changes the permanent limit from 14000 mA to 16000 mA and an installer requests a restart 12 s later, with flash writes succeeding
- **THEN** the unit restarts with a permanent limit of 16000 mA

#### Scenario: Restart right after a new schedule
- **WHEN** a user changes the schedule and a restart is requested 12 s later, with flash writes succeeding
- **THEN** the unit restarts with the new schedule

#### Scenario: Update right after a lower limit
- **WHEN** a user changes the permanent limit from 14000 mA to 8000 mA 12 s before the restart of an update, with flash writes succeeding
- **THEN** the new image starts with a permanent limit of 8000 mA

#### Scenario: Restart right after a new session limit
- **WHEN** a user sets a session limit and a restart is requested 12 s later, with flash writes succeeding
- **THEN** the unit restarts with that limit in force

#### Scenario: Restart right after a mode held by its rate limit
- **WHEN** a user sets mode Normal less than 10000 ms after the last write of a mode that charges, and a restart is requested at once, with flash writes succeeding
- **THEN** the unit restarts in mode Normal

#### Scenario: Off during the write of a setting
- **WHEN** a restart waits for the write of a new limit, which takes 3300 ms, and mode Off is set meanwhile, with flash writes succeeding
- **THEN** the unit restarts in mode Off

#### Scenario: Restart with an unsaved limit and energy to save
- **WHEN** a restart is requested during a charge, 12 s after a change of the permanent limit, with flash writes succeeding
- **THEN** the limit is stored, then the meter, then the unit restarts

#### Scenario: Unsaved limit with storage that fails
- **WHEN** a restart is requested 12 s after a change of the permanent limit and every flash write fails
- **THEN** the write is tried again while 5000 ms of the wait are left, then the unit restarts, at most 10000 ms after the request, with the values last stored
