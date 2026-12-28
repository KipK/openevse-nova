## Why

The three maximum currents of Electrical installation are typed in number fields. Nothing on the page shows the bounds before a refused save. The owner asked for sliders on 2026-12-28, like the other bounded settings: simpler, and the highest value is seen.

## What Changes

- The maximum current of the circuit, the controller maximum and the hardware maximum use the shared control: the value in large, − and + for 1 A, a slider with a position every 1 A.
- Circuit: from 6 A to the hardware maximum, 80 A while it was never set, and 24 A at level 1. The owner saw 80 A on a 32 A charger on 2026-12-28 and asked for this bound: the charger never gives more. The API still accepts 6 to 80 A.
- Controller: from 6 A to the lower of the installer maximum and the hardware maximum, the bounds of the API.
- Hardware: from the installer maximum to 79 A, the bounds of the API. It can be set only once, so nothing can be saved before the slider was moved, and the confirmation stays.
- At commissioning the circuit starts at 6 A, the lowest. The confirmation of commissioning stays.

## Out of scope

- The voltage and the calibration: they are typed from a measure or a label, and the calibration has no bounds.
- A fraction of an ampere for the circuit: the field took one, the slider does not. A stored one is shown as it is.

## Capabilities

### Modified Capabilities

- `web-ui`: how the three currents are set.

## Safety impact

The page alone changes: the API keeps its checks and refuses a value out of bounds. A slider moved by accident sends nothing, since each current keeps its own Save. A commissioning confirmed without a choice stores 6 A, the lowest current.

## Impact

`web-ui`, guides and their picture of the setup. No firmware, API or RAPI change. UI size to record.
