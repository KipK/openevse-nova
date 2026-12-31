## ADDED Requirements

### Requirement: An image reached by its access point only is confirmed when the page is served
While no station connection has succeeded since its start, Nova SHALL confirm a new image only once its access point runs and at least one HTTP connection of that access point is listening. The other conditions of the confirmation SHALL NOT change.

#### Scenario: Access point without its page
- **WHEN** a new image starts its access point but cannot start any of its HTTP connections, and is then restarted
- **THEN** it was not confirmed, and the previous image runs

#### Scenario: Access point served
- **WHEN** a new image starts with no stored network and its access point serves the page
- **THEN** the image is confirmed as before
