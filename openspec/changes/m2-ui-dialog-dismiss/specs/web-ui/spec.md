## ADDED Requirements

### Requirement: A click outside closes a window of the Charging screen
A click or a tap on the dimmed page around the limit or the Boost window SHALL close it as its Close button does: nothing is sent, and the focus returns to the control that opened it. A press that starts inside the window SHALL NOT close it, wherever it ends. Escape and Close SHALL keep working.

#### Scenario: Click beside the Boost window
- **WHEN** the Boost window is open on a desktop and the user clicks the dimmed page
- **THEN** the window closes, no command is sent, and the Boost button has the focus

#### Scenario: Slider released outside
- **WHEN** the user drags the slider of the duration and releases the pointer outside the window
- **THEN** the window stays open with the value of the slider

#### Scenario: Click inside
- **WHEN** the user clicks an empty part of the window
- **THEN** the window stays open
