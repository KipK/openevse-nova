## ADDED Requirements

### Requirement: Free heap with an encrypted MQTT session
Free heap after every service has started, with an encrypted MQTT session connected, SHALL be at least 64 KB (65,536 bytes) on the classic ESP32. While the option is off, the encrypted connection SHALL take no heap.

#### Scenario: Encrypted session connected
- **WHEN** the firmware has started every service, joined the network and connected an encrypted MQTT session
- **THEN** the reported free heap is at least 65,536 bytes

#### Scenario: Option off
- **WHEN** MQTT is connected without encryption
- **THEN** the reported free heap is at least 73,728 bytes
