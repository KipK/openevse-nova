## MODIFIED Requirements

### Requirement: Screen text setting
The page Light and screen SHALL offer who writes on the charger's two-line screen: the charger itself, Nova in English or Nova in French, whatever the language of the page. It SHALL say, whatever the charger, that this takes a two-line screen and a controller of version 8.2 or later. A save SHALL NOT ask for a restart, and SHALL NOT store what was typed for the light. When Nova writes the screen, the page SHALL offer whether it goes off at rest, on by default.

#### Scenario: Nothing chosen yet
- **WHEN** the installer opens the page on a unit where nothing was chosen
- **THEN** the charger's own text is selected

#### Scenario: Turned on
- **WHEN** the installer chooses French and saves
- **THEN** the document sent is {"display_text": "fr", "off_at_rest": true} and the page does not ask for a restart

#### Scenario: Screen stays lit
- **WHEN** Nova writes the screen, the installer unticks "Turn the screen off at rest" and saves
- **THEN** the document sent has `off_at_rest` false; with the charger's own text this choice is not offered
