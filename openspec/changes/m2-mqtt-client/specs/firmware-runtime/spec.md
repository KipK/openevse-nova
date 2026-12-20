# Spec Delta

## MODIFIED Requirements

### Requirement: The image fits the 4 MB OTA slot with headroom
The release application image for the classic ESP32 SHALL be at most 1,572,864 bytes (80 % of the 1,966,080-byte OTA slot of the 4 MB partition table) with TLS, and at most 1,372,864 bytes without TLS, so that 200,000 bytes stay free for TLS. The build SHALL report the size and fail above the bound that applies. Free heap after every service has started, with an MQTT session connected, SHALL be at least 72 KB (73,728 bytes) on the classic ESP32.

#### Scenario: Oversized image
- **WHEN** a release build without TLS produces an application image larger than 1,372,864 bytes
- **THEN** the build fails and reports the size

#### Scenario: Release image within its bound
- **WHEN** a release build without TLS produces an application image of at most 1,372,864 bytes
- **THEN** the build succeeds and reports the size against the gate of 1,372,864 bytes

#### Scenario: Heap after start
- **WHEN** the firmware has started every service, joined the network and connected its MQTT session
- **THEN** the reported free heap is at least 72 KB (73,728 bytes)

### Requirement: Images that are never shipped have their own size gate
The build SHALL gate `test` and `emu` application images, which are never shipped and never carry TLS, at 1,572,864 bytes, and SHALL keep the release bound unchanged. Every image kind SHALL embed the same UI assets.

#### Scenario: Test image with the full UI
- **WHEN** a `test` image with the UI at its budget is between 1,372,864 and 1,572,864 bytes
- **THEN** the build succeeds and reports the size against 1,572,864 bytes

#### Scenario: Release image over its bound
- **WHEN** a release image without TLS is larger than 1,372,864 bytes
- **THEN** the build fails and reports the size
