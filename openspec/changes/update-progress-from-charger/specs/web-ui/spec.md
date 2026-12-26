## ADDED Requirements

### Requirement: The update progress is what the charger has received
During an upload the progress SHALL be the part of the image that the charger has received, read from `firmware_update` in the state document at least every 2 s while the charger answers, never the part that the browser has handed to its system. A state read that fails or gets no answer SHALL change neither the progress nor the upload, and no state read SHALL start once the upload has ended.

#### Scenario: Browser ahead of the charger
- **WHEN** the browser has handed the whole image to its system and the charger's state reads 400,000 of 1,000,000 B received
- **THEN** the page shows 40 %

#### Scenario: State read fails during an upload
- **WHEN** the page shows 40 % and the next state read fails
- **THEN** the page still shows 40 %, the upload goes on, and a later state that reads 600,000 of 1,000,000 B shows 60 %

#### Scenario: Upload ended
- **WHEN** the charger accepts or refuses the image, or the page stops the upload
- **THEN** no further state read is sent for the progress
