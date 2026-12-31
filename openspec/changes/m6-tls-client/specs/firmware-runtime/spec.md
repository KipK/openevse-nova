## MODIFIED Requirements

### Requirement: Images that are never shipped have their own size gate
The build SHALL gate `test` and `emu` application images, which are never shipped, at 1,769,472 bytes (90 % of the OTA slot), and SHALL keep the release bound unchanged. A `test` image SHALL include the TLS client. Every image kind SHALL embed the same UI assets.

#### Scenario: Test image with the full UI
- **WHEN** a `test` image with the UI at its budget is between 1,422,864 and 1,769,472 bytes
- **THEN** the build succeeds and reports the size against 1,769,472 bytes

#### Scenario: Release image over its bound
- **WHEN** a release image without TLS is larger than 1,422,864 bytes
- **THEN** the build fails and reports the size
