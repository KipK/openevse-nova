## ADDED Requirements

### Requirement: Languages are published with each version
For each tag `vX.Y.Z`, the project SHALL publish on the same site the ten packs at an address made of that version and the code, before the file that names the latest version. The packs of the three latest versions SHALL stay available. The packs of `main` SHALL be published after each change of a translation on that branch, at an address of their own.

#### Scenario: New version
- **WHEN** the latest version becomes `v1.2.0`
- **THEN** the ten packs of `v1.2.0` can already be read

#### Scenario: Change on main
- **WHEN** a French text is corrected on `main` and the checks pass
- **THEN** the pack of `main` holds the correction, and the packs of the published versions do not change

## MODIFIED Requirements

### Requirement: Nova never looks for updates by itself
Nova SHALL contact the site only for a download that a user asked for, and, after an update of Nova, to bring the languages it keeps to its version.

#### Scenario: Unit left alone
- **WHEN** Nova runs for 24 h, nobody asks for an update or a language, and its languages are of its version
- **THEN** it opens no connection to the site

#### Scenario: No language kept
- **WHEN** Nova starts for the first time after an update and keeps no language
- **THEN** it opens no connection to the site
