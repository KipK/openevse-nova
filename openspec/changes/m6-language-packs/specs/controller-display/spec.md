## ADDED Requirements

### Requirement: The texts of the display need no language pack
The texts of the display in its nine languages, English, French, Spanish, German, Czech, Dutch, Italian, Portuguese and Hungarian, SHALL come from the translation files of the page, SHALL be in the firmware image, and SHALL be written whether or not the page's pack of that language is kept.

#### Scenario: No Internet
- **WHEN** Nova keeps no language, has no Internet and the installer chooses Spanish for the display
- **THEN** the display is in Spanish within 3000 ms, unless a display command just failed

#### Scenario: One file per language
- **WHEN** a word of the display is corrected in the Dutch translation file and the firmware is built
- **THEN** the display shows the corrected word, and the page is the same as before

#### Scenario: Pack removed
- **WHEN** the display is in Italian and the pack `it` is removed
- **THEN** the display stays in Italian

## MODIFIED Requirements

### Requirement: Texts fit the display
Every line SHALL have at most 16 characters, all printable ASCII, in the language chosen, whatever the state and the values. The languages SHALL be English, French, Spanish, German, Czech, Dutch, Italian, Portuguese and Hungarian. A letter with a mark SHALL be written without it, or as the language writes it in plain letters. Times SHALL be local, on 24 hours.

#### Scenario: Longest texts
- **WHEN** every state, cause and extreme value is written in each of the nine languages
- **THEN** no line exceeds 16 characters

#### Scenario: French text
- **WHEN** the language is French
- **THEN** no text has an accented character

#### Scenario: German text
- **WHEN** the language is German and a word has an umlaut
- **THEN** it is written with `ae`, `oe` or `ue`
