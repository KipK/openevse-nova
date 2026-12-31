## ADDED Requirements

### Requirement: An image reached by its access point only is confirmed when the page is served
When a new image runs with the access point up and no station connection, Nova SHALL confirm it only once at least one HTTP connection of the access point is listening. The other conditions and the time limit of the confirmation SHALL NOT change.

#### Scenario: Access point without its page
- **WHEN** a new image starts its access point but cannot start any of its HTTP connections before the time limit of the confirmation
- **THEN** the image is not confirmed, and the previous one runs after the restart

#### Scenario: Access point served
- **WHEN** a new image starts with no stored network and its access point serves the page
- **THEN** the image is confirmed as before
