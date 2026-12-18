# config-storage Specification

## Purpose

Defines where Nova keeps its configuration records in flash, how a record write behaves under power loss, how the first boot treats data left by another firmware, and how flash operations are bounded so that they never stall charging control for long.

## Requirements

### Requirement: Records live in the nvs partition found at boot
The firmware SHALL locate the data partition of subtype `nvs` by reading the partition table at boot, and SHALL store every configuration record there and nowhere else. If no such partition exists or the table cannot be read, every record SHALL be treated as unreadable, which the `config` capability maps to its fail-safe defaults.

#### Scenario: Repartitioned unit
- **WHEN** the unit's partition table places `nvs` at an offset other than 0x9000
- **THEN** Nova reads and writes its records at that offset

#### Scenario: No nvs partition
- **WHEN** the partition table has no `nvs` partition
- **THEN** Nova boots with every record unreadable: the installer gate is closed and installer access reports recovery required

### Requirement: One record write is atomic
Replacing or erasing one record SHALL leave, after any power loss, either the complete old record or the complete new one (or no record, for an erase). A write SHALL be reported failed only when the old record is known to be intact.

#### Scenario: Power cut during a write
- **WHEN** power is cut while the user record is being replaced
- **THEN** after restart the user record reads as the old or the new value, never a mix

#### Scenario: Power cut during a PIN change
- **WHEN** power is cut while the credentials record is being replaced or erased
- **THEN** after restart the credentials read as the old or the new value (or none, for an erase), and the PIN status is never "recovery_required"

### Requirement: Damaged data never reads as an older value
A record whose stored data is damaged after it was written SHALL never read as an older value: it reads as unreadable, or as the value written when the CRC vouches for it, until it is written again. The damage SHALL NOT make any other record unreadable unless the bytes naming the record are damaged too.

#### Scenario: Damage after a write
- **WHEN** the installer maximum was lowered from 32000 to 16000 mA and the stored installer record is later damaged
- **THEN** after restart the installer record reads as unreadable (gate closed) or as 16000 mA, never 32000 mA, until the installer maximum is stored again, and the other records read as before

### Requirement: Foreign data is formatted, Nova data never is
On boot, if the `nvs` partition is fully erased, or every non-erased sector carries a valid ESP-IDF NVS page header (state, version, checksum: upstream data), Nova SHALL erase the partition and start with no records. Other content it cannot read, except a format cut short, SHALL NOT be written or erased: every record SHALL be treated as unreadable and the storage SHALL stay read-only until a physical erase. Corruption reported while running SHALL make the storage read-only until the next boot.

#### Scenario: First boot after switching from upstream
- **WHEN** Nova boots for the first time on a unit whose `nvs` holds upstream ESP-IDF NVS pages
- **THEN** Nova formats the partition and starts as a fresh unit (unclaimed, gate closed until commissioning)

#### Scenario: Corrupted Nova storage
- **WHEN** Nova's own storage cannot be read and is not upstream data
- **THEN** nothing is written or erased in the partition until a physical erase, the installer gate is closed, installer access reports recovery required, and no PIN claim is possible

#### Scenario: Commands on corrupted storage
- **WHEN** a user sets mode Off on a unit whose storage is corrupted
- **THEN** the mode applies, the write is reported failed with the settings-not-saved warning, and the partition bytes are unchanged

#### Scenario: Corruption found at run time
- **WHEN** the storage reports corruption during a write on a unit that booted with readable storage
- **THEN** no further write or erase reaches the partition until the next boot, every later write is reported failed with the settings-not-saved warning, and the running image is not marked valid if it was not yet

### Requirement: A format cut short is formatted again
On boot, if the `nvs` partition holds what a format (an erase in address order) cut short leaves, in address order erased sectors, then one sector with neither a valid ESP-IDF NVS page header nor a written page marker of Nova's storage, then sectors that are erased or carry a valid header, Nova SHALL erase the partition and start with no records. Nova's own storage always has a sector with a written page marker, so it is never erased by this rule.

#### Scenario: Format cut short
- **WHEN** power is cut while Nova formats a partition holding upstream ESP-IDF NVS pages
- **THEN** at the next boot Nova formats the partition again and starts as a fresh unit

#### Scenario: Unknown NVS data
- **WHEN** two sectors of the partition hold pages without a valid ESP-IDF NVS header and without Nova's page markers
- **THEN** nothing is written or erased in the partition until a physical erase, and every record is unreadable

### Requirement: Flash operations stall control for one operation at a time
An operation is one flash write or erase call. Each operation SHALL pause the control core for at most that operation, never inside the critical section the two cores share, and while it is paused the network core SHALL run nothing but the flash operation itself. The firmware SHALL let the control loop complete at least one turn between two consecutive operations. A configuration operation that cannot start SHALL be reported failed with the old record intact.

#### Scenario: Flash operation in the single-core layout
- **WHEN** a flash operation runs on a chip that uses the single-core layout (spec `firmware-runtime`)
- **THEN** no core is parked, the control thread does not run during the operation, and it completes a turn between two consecutive operations

#### Scenario: Erase storm during a charge
- **WHEN** configuration sector erases run once every 2 s for 10 minutes while the controller is polled
- **THEN** the RAPI link never goes down, no heartbeat pulse is missed, and every frame lost to a pause is recovered by a retry

#### Scenario: Flash churn with command traffic
- **WHEN** flash operations run continuously for 10 minutes while clients send commands and installer changes
- **THEN** the firmware neither hangs nor restarts, and every command is answered

#### Scenario: Back-to-back writes
- **WHEN** a factory reset issues its erases in sequence
- **THEN** the control loop runs at least one turn between any two of them
