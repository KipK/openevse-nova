# Spec Delta

## MODIFIED Requirements

### Requirement: The embedded UI fits its gzip budget
The firmware build SHALL fail when the embedded UI assets total more than 110,592 B gzip as embedded.

#### Scenario: Oversized UI
- **WHEN** the UI directory compresses to more than 110,592 B
- **THEN** the firmware build fails with the measured size
