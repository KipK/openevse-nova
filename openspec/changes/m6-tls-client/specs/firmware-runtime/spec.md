## MODIFIED Requirements

### Requirement: The image fits the 4 MB OTA slot with headroom
The release application image for the classic ESP32, which includes the TLS client, SHALL be at most 1,572,864 bytes (80 % of the 1,966,080-byte OTA slot of the 4 MB partition table). The build SHALL report the size and fail above that bound. Free heap after every service has started, with an unencrypted MQTT session connected, SHALL be at least 72 KB (73,728 bytes) on the classic ESP32.

#### Scenario: Oversized image
- **WHEN** a release build produces an application image larger than 1,572,864 bytes
- **THEN** the build fails and reports the size

#### Scenario: Release image within its bound
- **WHEN** a release build produces an application image of at most 1,572,864 bytes
- **THEN** the build succeeds and reports the size against the gate of 1,572,864 bytes

#### Scenario: Heap after start
- **WHEN** the firmware has started every service, joined the network and connected its unencrypted MQTT session
- **THEN** the reported free heap is at least 72 KB (73,728 bytes)

### Requirement: Images that are never shipped have their own size gate
The build SHALL gate `test` and `emu` application images, which are never shipped, at 1,769,472 bytes (90 % of the OTA slot), and SHALL keep the release bound unchanged. A `test` image SHALL include the same TLS client as the release image. Every image kind SHALL embed the same UI assets.

#### Scenario: Test image with the full UI
- **WHEN** a `test` image with the UI at its budget is between 1,572,864 and 1,769,472 bytes
- **THEN** the build succeeds and reports the size against 1,769,472 bytes

#### Scenario: Release image over its bound
- **WHEN** a release image is larger than 1,572,864 bytes
- **THEN** the build fails and reports the size
