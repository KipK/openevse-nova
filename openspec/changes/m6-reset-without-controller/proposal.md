# Proposal

## Why

The button of the Wi-Fi board refuses to erase everything when no controller answers. A board on a desk, out of the
charger, can then only be erased by USB, and the controller is usually unplugged while the board is flashed (owner,
2027-01-02).

## What Changes

- A board that no controller has answered since Nova started accepts the same gesture, and erases everything.
- A controller that answered and then fell silent still refuses: a car may be charging.
- The guides say so, in the twelve languages.

## Capabilities

### Modified Capabilities

- `physical-recovery`: when a physical reset is allowed, and what proves it.

## Impact

`rapi` (one function), `api::reset::board`, the `button` and `control` glue, the guides. No route, no stored format, no
setting, no command to the controller.
