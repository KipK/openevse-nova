# Spec Delta

## ADDED Requirements

### Requirement: Images that are never shipped have their own size gate
The build SHALL gate `test` and `emu` application images, which are never shipped and never carry TLS, at 1,572,864 bytes, and SHALL keep the release bound unchanged. Every image kind SHALL embed the same UI assets.

#### Scenario: Test image with the full UI
- **WHEN** a `test` image with the UI at its budget is between 1,172,864 and 1,572,864 bytes
- **THEN** the build succeeds and reports the size against 1,572,864 bytes

#### Scenario: Release image over its bound
- **WHEN** a release image without TLS is larger than 1,172,864 bytes
- **THEN** the build fails and reports the size
