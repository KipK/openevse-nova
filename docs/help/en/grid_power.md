# Grid power

The power of the **whole house**, car included: the total, if you have three phases. Load shedding with a power limit needs it, and so does solar charging that follows the grid.

Type the **topic**, not a number. Example: nova/meter/grid_power. Choose the power (W or VA), not the energy (kWh).

- **Positive**: the house takes power from the grid.
- **Negative**: the house sends power to the grid. Without solar panels, this must never show.

Example: the house takes 1.24 kW. The topic must send 1240, not 1.24.

To check, switch on a kettle: the value should rise by about 2,000 W.

- **Wrong way round?** Change the sign in your home automation (**factor: -1** in the guide's example).
- **About 1000 times too small?** Your meter sends kW: convert to W (**factor: 1000**).

**W or VA?** Some meters, such as the French Linky, give VA (volt-amperes), a unit close to the watt: in the same direction, the number of VA is never smaller than that of W. Nova counts 1 VA as 1 W. This is careful for load shedding, not always for solar charging: with battery first, Nova needs W.

**Linky with solar panels:** send one value, drawn minus sent, never two topics. **Three-phase Linky in standard mode:** what you draw is total_apparent_power.

[Full guide](../../en/home-meter.md#home-assistant-automation)
