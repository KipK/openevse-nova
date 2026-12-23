# When meter values stop arriving

Without meter values, Nova no longer sees what the house uses. Choose what it does then:

- **Pause charging**: the safe choice. The car does not charge while the meter is silent.
- **Charge at 6 A**: the slowest charge, about 1400 W on one phase, or 4100 W on three.

Choose 6 A only if the house and the car together can never go over your limit at that power. With a small supply, pausing is safer.

Example: with a 6 kVA supply, an oven, a water heater and a heater can already use 5500 W. The car would add 1400 W and could trip the main breaker.

If the last values left no room for the car, charging stays paused even with 6 A. But if Nova restarts, it forgets those values, and the car may charge at 6 A even if the house uses too much.

When the values come back, charging returns to normal by itself.

[Full guide](../../en/load-shedding.md#if-the-meter-stops)
