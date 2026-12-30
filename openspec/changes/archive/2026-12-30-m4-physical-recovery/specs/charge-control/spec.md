## ADDED Requirements

### Requirement: A wake during a link cut ends no user pause
A wake of the controller that is reported before the link is synced again, or first read by that sync, SHALL NOT end a user pause, whether or not a stop was reported in the same cut: it may be a controller restart that nobody saw. The scenario "Local wake with a button that Nova does not own" applies to a synced link.

#### Scenario: Stop and wake in the same cut
- **WHEN** the link is down, the controller stops on its own and its `$AT FE` reaches Nova, then the controller wakes before the link is synced again
- **THEN** the user pause stays and `$FS` is sent after the sync

#### Scenario: Press after the cut
- **WHEN** a user pause was kept that way with a button that Nova does not own, the controller sleeps again with the link synced, and a press then wakes it
- **THEN** the user pause ends and the status is "charging"
