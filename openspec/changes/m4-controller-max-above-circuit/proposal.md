## Why

With the controller and the circuit both at 16 A, lowering the circuit to 10 A leaves "16 A" above a slider that ends at 10 A. The owner read it as a bug on 2026-12-29. They also understood from "Used by the charger when Nova does not control it" that a lower controller maximum does not limit a charge run by Nova. It does: the controller never applies more than its own maximum.

## What Changes

- A controller maximum above its bound: the slider and its figure stand at the bound, Save is enabled, and an amber notice above it says in large "The controller is still at 16 A. Save to lower it to 10 A." The first version, a plain line, was too discreet: the owner thought that the controller had followed (test charger, 2026-12-29).
- The sentence of the setting becomes "The charge never goes above this current, even without Nova."
- Electrical installation groups its settings under two headings, "Nova settings" and "Controller settings (EVSE module)": nothing told which of the two a maximum belongs to (owner, 2026-12-29).

## Out of scope

- Nova lowering the controller maximum by itself: nothing is sent before Save, as for every setting of the controller.

## Capabilities

### Modified Capabilities

- `web-ui`: the slider of the controller maximum, the two groups of Electrical installation.

## Safety impact

None: display only. Nova already never asks for more than the circuit, and the page still says that the controller may use its own maximum after a restart, until Nova sets the current.

## Impact

`web-ui`, both guides.
