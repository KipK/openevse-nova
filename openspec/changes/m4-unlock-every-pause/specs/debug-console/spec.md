## MODIFIED Requirements

### Requirement: Nova's re-apply is visible
For every accepted console set, the answer and the console SHALL state what Nova does next (restores its state, keeps the change, or does not undo it), and when Nova sends a frame that undoes the change, the console SHALL show that frame tagged with the console request number.

#### Scenario: Current restored
- **WHEN** Nova's target is 16 A, the installer maximum 32 A, and an installer sends `$SC 24 V`
- **THEN** the answer says Nova restores its state, and within 2000 ms of the reply the console shows `$SC 16 V` sent by Nova, tagged as the re-apply of that request, whether or not the controller sent `$AT`

#### Scenario: Resume against a pause
- **WHEN** the user paused the charge more than 30 s ago (and more than 60 s after the previous console run-state frame) and an installer sends `$FE`
- **THEN** the answer says Nova restores its state, and Nova sends `$FS` within 2000 ms of seeing the controller active, tagged as the re-apply

#### Scenario: Sleep on a wake target is kept
- **WHEN** Nova runs the charge after a resume and an installer sends `$FS`
- **THEN** the answer says Nova keeps it, Nova sends no `$FE`, and the status is a user pause until a resume

#### Scenario: Disable is not undone
- **WHEN** no vehicle is charging and an installer sends `$FD`
- **THEN** the answer says Nova does not undo it, Nova sends nothing to the disabled controller, and a console `$FE` 60 s later enables it again
