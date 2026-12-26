## ADDED Requirements

### Requirement: The update progress is what the charger has received
During an upload the progress SHALL be the part of the image that the charger has received, read from `firmware_update` in the state document 1 s after the previous read ended, each read given 5 s at most, never the part that the browser has handed to its system. A state read that fails or gets no answer SHALL change neither the progress nor the upload, and no state read SHALL start once the upload has ended.

#### Scenario: Browser ahead of the charger
- **WHEN** the browser has handed the whole image to its system and the charger's state reads 400,000 of 1,000,000 B received
- **THEN** the page shows 40 %

#### Scenario: State read fails during an upload
- **WHEN** the page shows 40 % and the next state read fails
- **THEN** the page still shows 40 %, the upload goes on, and a later state that reads 600,000 of 1,000,000 B shows 60 %

#### Scenario: Upload ended
- **WHEN** the charger accepts or refuses the image, or the page stops the upload
- **THEN** no further state read is sent for the progress

## MODIFIED Requirements

### Requirement: One HTTP request at a time
The UI SHALL have at most one HTTP request to Nova in flight. Further requests SHALL wait in a queue, and a queued command SHALL be dropped, never sent, when commands are no longer allowed (connection lost, controller link down, Nova stalled). The reading of a help text does not go to Nova: it SHALL neither wait in this queue nor delay it. The state reads that follow an update's progress run beside the upload, one at a time, outside this queue.

#### Scenario: Two actions through the access point
- **WHEN** the user pauses while a re-read of an installer resource is in flight, with the stream open through the access point
- **THEN** the pause is sent after the re-read has ended, and the page never has more than two connections open

#### Scenario: Queued command after a connection loss
- **WHEN** a command waits in the queue and the stream is declared lost
- **THEN** the command is never sent and its control shows it was not sent

#### Scenario: Slow help text
- **WHEN** a help text has not arrived yet and the page refreshes its values from Nova
- **THEN** the request to Nova is sent at once

#### Scenario: State read during an upload
- **WHEN** an image is being uploaded with the stream closed and the page reads the state for the progress
- **THEN** the page has two connections open at most, the upload and that read
