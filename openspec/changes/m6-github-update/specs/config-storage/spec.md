## ADDED Requirements

### Requirement: Records of a later image never cost the known ones
The storage may hold records of kinds that the running image does not know, left by a later image. They SHALL NOT make a known record unreadable or the storage read-only, a power cut at any point of a store or of the collection of a page included. Without damage to the flash, the later image SHALL find them again as it left them.

#### Scenario: Power cut while a page is collected
- **WHEN** the power is cut at any point of a store that collects a page holding records of unknown kinds
- **THEN** after restart every known record reads as before, the one being stored as its old or its new value, the next store succeeds, and the later image finds its records

#### Scenario: Damaged record of an unknown kind
- **WHEN** one byte of the content of the last record written, of an unknown kind, is damaged
- **THEN** every known record reads as before and can be stored
