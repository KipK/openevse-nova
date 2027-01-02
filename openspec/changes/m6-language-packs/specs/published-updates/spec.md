## ADDED Requirements

### Requirement: The site holds the languages
Each time the site is made, it SHALL hold the packs of every version tag, one for each language that the tag has, each made from the files of that tag at an address made of the version and the code, and those of `main` at an address of their own. The packs of a tag SHALL stay when its release is withdrawn. The file that names the versions SHALL hold nothing else than one version for each channel. A language file that cannot be read SHALL leave the site as it is.

#### Scenario: New version
- **WHEN** the site names `v1.2.0` as the latest version
- **THEN** the packs of `v1.2.0` can be read on it

#### Scenario: Charger on an old version
- **WHEN** five versions were published after `v1.0.0`
- **THEN** the packs of `v1.0.0` can still be read, and are those of its tag

#### Scenario: Development version
- **WHEN** a development image is published and a French text was corrected on `main`
- **THEN** the pack `fr` of `main` holds the correction, and those of the versions do not change

#### Scenario: Page of an earlier image
- **WHEN** a page that does not know the languages reads the file of the versions
- **THEN** it finds the three channels as before

## MODIFIED Requirements

### Requirement: Nova never looks for updates by itself
Nova SHALL contact the site only when a page asks for it: for an update that a user asked for, or for a language that a user asked for or reads.

#### Scenario: Unit left alone
- **WHEN** Nova runs for 24 h and nobody asks for an update
- **THEN** it opens no connection to the site

#### Scenario: Language kept, no page opened
- **WHEN** Nova starts for the first time after an update, keeps `fr` of the former version, and no page is opened
- **THEN** it opens no connection to the site
