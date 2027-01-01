## ADDED Requirements

### Requirement: Free heap with an encrypted MQTT session
Free heap after every service has started, with an encrypted MQTT session connected, SHALL be at least 72 KB (73,728 bytes) on the classic ESP32, while the access point is off. While the option is off, the encrypted connection SHALL take no heap. An encrypted connection SHALL be refused with `no_memory` if it would leave less than 43,264 bytes free.

#### Scenario: Encrypted session connected
- **WHEN** the firmware has started every service, joined the network and connected an encrypted MQTT session
- **THEN** the reported free heap is at least 73,728 bytes

#### Scenario: Option off
- **WHEN** MQTT is connected without encryption
- **THEN** the reported free heap is at least 73,728 bytes

#### Scenario: Short of memory
- **WHEN** the memory of an encrypted connection would leave less than 43,264 bytes free
- **THEN** the status shows `no_memory`, the unit does not reset, and a page can be opened to give an Off
