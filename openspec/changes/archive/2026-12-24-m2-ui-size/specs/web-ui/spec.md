## ADDED Requirements

### Requirement: Compact production styles
The production UI SHALL minify component styles together and bundle them in app.js with deterministic, distinct scopes. The local console SHALL remain available offline.

#### Scenario: Repeat build
- **WHEN** the same sources are built in different checkout paths
- **THEN** the generated assets match and no separate CSS request is needed

#### Scenario: Invalid packaging
- **WHEN** the expected stylesheet is missing
- **THEN** the production build fails

### Requirement: Review embedded size changes
CI SHALL report the base and proposed compressed UI sizes, signed change and remaining budget in bytes for pull requests using the firmware gzip algorithm.

#### Scenario: PR with a baseline
- **WHEN** a pull request changes the embedded UI
- **THEN** its job summary compares both totals including every embedded file

#### Scenario: No baseline
- **WHEN** the base revision contains no UI
- **THEN** the report identifies the missing comparison and the size gate still applies
